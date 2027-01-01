//! Real music tracks, one optional file for each part of the prologue.
//!
//! A background thread listens through every file once to find its loudness and its silent ends.
//! After that a track is streamed from disk. A file that is missing or damaged only means that
//! the built-in music plays for that part.

use std::{
    collections::BTreeMap,
    f64::consts::FRAC_PI_2,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError, channel},
    time::Duration,
};

use kira::{
    Frame,
    manager::AudioManager,
    sound::{
        FromFileError, PlaybackState,
        static_sound::StaticSoundData,
        streaming::{StreamingSoundData, StreamingSoundHandle},
    },
    tween::Tween,
};
use uc_core::MusicSlot;

/// File endings in the order they are tried.
const ENDINGS: [&str; 4] = ["mp3", "ogg", "wav", "flac"];
/// Seconds for changing from one track to another.
pub(crate) const CHANGE_SECS: f32 = 1.2;
/// Seconds in which the end of a track is blended into its beginning.
const LOOP_BLEND_SECS: f32 = 2.0;
/// Loudness every track is brought to, close to the built-in music.
const TARGET_LOUDNESS: f32 = 0.11;
/// Highest peak left after evening out. The music level is far below 1, so this cannot clip.
const PEAK_LIMIT: f32 = 1.8;
const BLOCK_SECS: f32 = 0.05;
/// A quiet beginning or fade longer than this is taken for music and kept.
const LONGEST_TRIM_SECS: f32 = 12.0;
/// A calm track rests at its next end once it has played this long.
pub(crate) const PLAY_BEFORE_REST_SECS: f32 = 70.0;

/// Seconds a calm part stays without music now and then, so three minutes there never tire.
pub(crate) fn rest_secs(slot: MusicSlot) -> f32 {
    match slot {
        MusicSlot::Hide => 18.0,
        MusicSlot::SafeRoom | MusicSlot::Threshold => 16.0,
        MusicSlot::Cafe => 14.0,
        MusicSlot::Trap => 8.0,
        MusicSlot::SmallOne | MusicSlot::Rift | MusicSlot::Run | MusicSlot::Chase | MusicSlot::Tailors => 0.0,
    }
}

/// What listening through a file once has shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TrackFacts {
    pub(crate) gain: f32,
    /// The part between the silent ends, in seconds.
    pub(crate) start: f64,
    pub(crate) end: f64,
}

/// Measures loudness and the silent or faded ends. `None` for silence and unusable sound.
pub(crate) fn measure(frames: &[Frame], sample_rate: u32) -> Option<TrackFacts> {
    let block = ((sample_rate as f32 * BLOCK_SECS) as usize).max(1);
    let power: Vec<f32> = frames
        .chunks(block)
        .map(|c| {
            let sum: f32 = c.iter().map(|f| (f.left * f.left + f.right * f.right) * 0.5).sum();
            sum / c.len() as f32
        })
        .collect();
    let peak = frames.iter().map(|f| f.left.abs().max(f.right.abs())).fold(0.0, f32::max);
    if !peak.is_finite() || power.iter().any(|p| !p.is_finite()) {
        return None;
    }
    // Loudness of the parts that are clearly music: first drop silence, then long quiet stretches.
    let mean_above = |floor: f32| {
        let (sum, n) = power.iter().filter(|p| **p > floor).fold((0.0, 0), |(s, n), p| (s + p, n + 1));
        (n > 0).then(|| sum / n as f32)
    };
    let rough = mean_above(1.0e-7)?;
    let loudness = mean_above(rough * 0.1)?.sqrt();
    let gain = (TARGET_LOUDNESS / loudness).clamp(0.1, 5.0).min(PEAK_LIMIT / peak);

    let longest = (LONGEST_TRIM_SECS / BLOCK_SECS) as usize;
    let quiet = |share: f32| move |p: &&f32| p.sqrt() < loudness * share;
    let trimmed = |n: usize| if n > longest { 0 } else { n };
    let head = trimmed(power.iter().take_while(quiet(0.05)).count());
    let tail = trimmed(power.iter().rev().take_while(quiet(0.2)).count());
    let secs = |blocks: usize| (blocks * block) as f64 / sample_rate as f64;
    let whole = frames.len() as f64 / sample_rate as f64;
    let (start, end) = (secs(head), whole - secs(tail));
    let usable = end - start > 1.0;
    Some(TrackFacts {
        gain,
        start: if usable { start } else { 0.0 },
        end: if usable { end } else { whole },
    })
}

enum Shelf {
    /// Being listened through.
    Waiting(PathBuf),
    Ready(PathBuf, TrackFacts),
}

struct Voice {
    slot: MusicSlot,
    facts: TrackFacts,
    handle: StreamingSoundHandle<FromFileError>,
    /// 0 silent, 1 full. Moves towards `goal` over `secs`.
    fade: f32,
    goal: f32,
    secs: f32,
}

type Opened = Option<StreamingSoundData<FromFileError>>;

/// Plays the track of the wanted slot, if there is one.
#[derive(Default)]
pub(crate) struct TrackPlayer {
    shelf: BTreeMap<MusicSlot, Shelf>,
    measured: Option<Receiver<(MusicSlot, Option<TrackFacts>)>>,
    voices: Vec<Voice>,
    /// A file being opened, and the seconds its voice will take to come in.
    opening: Option<(MusicSlot, f32, Receiver<Opened>)>,
    /// Where a track was left, so hiding twice does not start the same music twice.
    left_at: BTreeMap<MusicSlot, f64>,
    /// Seconds of music since the last rest, and seconds of rest still to come.
    played: f32,
    rest: f32,
}

/// What the player should do this frame.
pub(crate) struct TrackOrder {
    pub(crate) slot: Option<MusicSlot>,
    /// Music volume before each track's own correction.
    pub(crate) level: f64,
    /// New playback speed, when it has changed.
    pub(crate) rate: Option<f64>,
    pub(crate) dt: f32,
    pub(crate) tween: Tween,
}

impl TrackPlayer {
    /// Looks for files in `folder` and starts to measure them in the background.
    pub(crate) fn load(folder: &Path) -> Self {
        let mut shelf = BTreeMap::new();
        let mut jobs = Vec::new();
        for slot in MusicSlot::ALL {
            let found = ENDINGS
                .iter()
                .map(|ending| folder.join(format!("{}.{ending}", slot.file_stem())))
                .find(|path| path.is_file());
            if let Some(path) = found {
                jobs.push((slot, path.clone()));
                shelf.insert(slot, Shelf::Waiting(path));
            }
        }
        let (send, measured) = channel();
        // One file after the other, so only one decoded track is in memory at a time.
        std::thread::spawn(move || {
            for (slot, path) in jobs {
                // A decoder that panics on a broken file must not take the other tracks with it.
                let facts = std::panic::catch_unwind(|| {
                    let sound = StaticSoundData::from_file(&path).ok()?;
                    measure(&sound.frames, sound.sample_rate)
                });
                if send.send((slot, facts.ok().flatten())).is_err() {
                    return;
                }
            }
        });
        Self { shelf, measured: Some(measured), ..Self::default() }
    }

    /// Whether `slot` has a track, or a file that may still turn out to be one.
    pub(crate) fn has(&self, slot: MusicSlot) -> bool {
        self.shelf.contains_key(&slot)
    }

    /// Whether a track can be heard right now.
    #[cfg(test)]
    pub(crate) fn sounding(&self) -> bool {
        !self.voices.is_empty()
    }

    /// Stops at once, as a scare needs it.
    pub(crate) fn cut(&mut self) {
        self.opening = None;
        self.rest = 0.0;
        for mut voice in self.voices.drain(..) {
            voice.handle.stop(Tween { duration: Duration::from_millis(30), ..Default::default() });
        }
    }

    fn open(&mut self, slot: MusicSlot, at: Option<f64>, fade_secs: f32) {
        let Some(Shelf::Ready(path, facts)) = self.shelf.get(&slot) else {
            return;
        };
        let (path, facts) = (path.clone(), *facts);
        let begin = at.unwrap_or(facts.start);
        let (send, receive) = channel();
        // Reading a file's header can take a few milliseconds, which would be a visible hitch.
        std::thread::spawn(move || {
            let opened = std::panic::catch_unwind(|| StreamingSoundData::from_file(&path).ok());
            let sound = opened.ok().flatten().map(|sound| {
                // The blend below normally comes first. The region only helps if the game stood still.
                sound.start_position(begin).loop_region(facts.start..facts.end).volume(0.0)
            });
            let _ = send.send(sound);
        });
        self.opening = Some((slot, fade_secs, receive));
    }

    /// Takes in what the listening thread has found out.
    fn collect(&mut self) {
        while let Some(result) = self.measured.as_ref().map(Receiver::try_recv) {
            match result {
                Ok((slot, Some(facts))) => {
                    if let Some(Shelf::Waiting(path)) = self.shelf.remove(&slot) {
                        self.shelf.insert(slot, Shelf::Ready(path, facts));
                    }
                }
                Ok((slot, None)) => {
                    self.shelf.remove(&slot);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.measured = None;
                    self.shelf.retain(|_, s| matches!(s, Shelf::Ready(..)));
                }
            }
        }
    }

    pub(crate) fn update(&mut self, manager: &mut AudioManager, order: &TrackOrder) {
        let want = order.slot;
        self.collect();

        let answer = self.opening.as_ref().and_then(|(slot, secs, receive)| match receive.try_recv() {
            Ok(sound) => Some((*slot, *secs, sound)),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some((*slot, *secs, None)),
        });
        if let Some((slot, secs, sound)) = answer {
            self.opening = None;
            let facts = match self.shelf.get(&slot) {
                Some(Shelf::Ready(_, facts)) => Some(*facts),
                _ => None,
            };
            match (facts, sound.and_then(|sound| manager.play(sound).ok())) {
                (Some(facts), Some(handle)) => {
                    // The older voice of the same track hands over to this one.
                    for voice in &mut self.voices {
                        voice.goal = 0.0;
                        voice.secs = secs;
                    }
                    self.voices.push(Voice { slot, facts, handle, fade: 0.0, goal: 1.0, secs });
                }
                _ => {
                    self.shelf.remove(&slot);
                }
            }
        }

        // Leave tracks that are no longer wanted.
        for voice in &mut self.voices {
            if voice.goal > 0.0 && Some(voice.slot) != want {
                voice.goal = 0.0;
                voice.secs = CHANGE_SECS;
                self.left_at.insert(voice.slot, voice.handle.position());
                self.played = 0.0;
                self.rest = 0.0;
            }
        }
        if self.opening.as_ref().is_some_and(|(slot, ..)| Some(*slot) != want) {
            self.opening = None;
        }

        self.rest = (self.rest - order.dt).max(0.0);
        if let Some(slot) = want
            && self.opening.is_none()
            && self.rest <= 0.0
        {
            let blend = LOOP_BLEND_SECS as f64;
            match self.voices.iter_mut().find(|v| v.goal > 0.0) {
                None => {
                    // Great moments always begin at the beginning.
                    let resume = !matches!(slot, MusicSlot::Rift | MusicSlot::Tailors);
                    let at = self.left_at.remove(&slot).filter(|_| resume);
                    self.open(slot, at, CHANGE_SECS);
                }
                Some(voice) => {
                    self.played += order.dt;
                    let length = voice.facts.end - voice.facts.start;
                    if length > blend * 3.0 && voice.handle.position() >= voice.facts.end - blend {
                        if self.played >= PLAY_BEFORE_REST_SECS && rest_secs(slot) > 0.0 {
                            voice.goal = 0.0;
                            voice.secs = LOOP_BLEND_SECS;
                            self.rest = rest_secs(slot);
                            self.played = 0.0;
                        } else {
                            self.open(slot, None, LOOP_BLEND_SECS);
                        }
                    }
                }
            }
        }

        let mut broken = Vec::new();
        self.voices.retain_mut(|voice| {
            voice.fade = crate::move_toward(voice.fade, voice.goal, order.dt / voice.secs.max(0.01));
            if voice.handle.state() == PlaybackState::Stopped {
                broken.push(voice.slot);
                return false;
            }
            if voice.fade <= 0.0 && voice.goal <= 0.0 {
                voice.handle.stop(order.tween);
                return false;
            }
            // Equal power: two halves of a crossfade together stay as loud as one track.
            let curve = (voice.fade as f64 * FRAC_PI_2).sin();
            voice.handle.set_volume(order.level * voice.facts.gain as f64 * curve, order.tween);
            if let Some(rate) = order.rate {
                voice.handle.set_playback_rate(rate, order.tween);
            }
            true
        });
        for slot in broken {
            self.shelf.remove(&slot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SAMPLE_RATE;

    fn tone(secs: f32, level: impl Fn(f32) -> f32) -> Vec<Frame> {
        (0..(secs * SAMPLE_RATE as f32) as usize)
            .map(|i| {
                let t = i as f32 / SAMPLE_RATE as f32;
                Frame::from_mono((t * 440.0 * std::f32::consts::TAU).sin() * level(t))
            })
            .collect()
    }

    #[test]
    fn tracks_are_evened_out_and_lose_their_silent_ends() {
        let quiet = measure(&tone(8.0, |_| 0.05), SAMPLE_RATE).unwrap();
        let loud = measure(&tone(8.0, |_| 0.9), SAMPLE_RATE).unwrap();
        assert!((quiet.gain * 0.05 - loud.gain * 0.9).abs() < 0.005, "{quiet:?} {loud:?}");

        // Two silent seconds, six of music, then a three-second fade and silence.
        let shape = |t: f32| match t {
            t if t < 2.0 => 0.0,
            t if t < 8.0 => 0.3,
            t if t < 11.0 => 0.3 * (11.0 - t) / 3.0,
            _ => 0.0,
        };
        let facts = measure(&tone(12.0, shape), SAMPLE_RATE).unwrap();
        assert!((facts.start - 2.0).abs() < 0.1, "{facts:?}");
        assert!(facts.end > 9.5 && facts.end < 10.9, "{facts:?}");

        assert_eq!(measure(&tone(2.0, |_| 0.0), SAMPLE_RATE), None);
        assert_eq!(measure(&[], SAMPLE_RATE), None);
        assert_eq!(measure(&[Frame::from_mono(f32::NAN); 9000], SAMPLE_RATE), None);
    }

    fn wav(frames: &[Frame]) -> Vec<u8> {
        let data: Vec<u8> = frames
            .iter()
            .flat_map(|f| [f.left, f.right])
            .flat_map(|v| ((v * 32767.0) as i16).to_le_bytes())
            .collect();
        let len = data.len() as u32;
        let head: [&[u8]; 10] = [
            b"RIFF",
            &(36 + len).to_le_bytes(),
            b"WAVEfmt ",
            &16u32.to_le_bytes(),
            &[1, 0, 2, 0],
            &SAMPLE_RATE.to_le_bytes(),
            &(SAMPLE_RATE * 4).to_le_bytes(),
            &[4, 0, 16, 0],
            b"data",
            &len.to_le_bytes(),
        ];
        [head.concat(), data].concat()
    }

    #[test]
    #[ignore = "takes 12 seconds and needs a sound device; plays silently"]
    fn a_real_file_streams_loops_and_hands_over() {
        let folder = std::env::temp_dir().join(format!("uc_stream_test_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("08_chase.wav"), wav(&tone(8.0, |_| 0.3))).unwrap();
        let mut manager =
            AudioManager::<kira::manager::backend::DefaultBackend>::new(Default::default()).unwrap();
        let mut player = TrackPlayer::load(&folder);
        let mut both = false;
        let mut restarted = false;
        let mut last = 0.0;
        for i in 0..240 {
            // The part changes at the very end.
            let slot = (i < 210).then_some(MusicSlot::Chase);
            let tween = Tween::default();
            player.update(&mut manager, &TrackOrder { slot, level: 0.0, rate: None, dt: 0.05, tween });
            both |= player.voices.len() == 2;
            if let Some(voice) = player.voices.iter().find(|v| v.goal > 0.0) {
                restarted |= voice.handle.position() < last;
                last = voice.handle.position();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(both && restarted, "the end must blend into the beginning");
        assert!(!player.sounding(), "a track must leave with its part");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    #[ignore = "listens through the files in UC_TRACKS_DIR and crosses each loop point, silently"]
    fn the_games_own_tracks_measure_and_loop() {
        let Some(folder) = std::env::var_os("UC_TRACKS_DIR").map(PathBuf::from) else {
            return;
        };
        let start = std::time::Instant::now();
        let mut player = TrackPlayer::load(&folder);
        while player.measured.is_some() {
            player.collect();
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("all measured in {:?}", start.elapsed());
        let mut manager =
            AudioManager::<kira::manager::backend::DefaultBackend>::new(Default::default()).unwrap();
        let ready: Vec<(MusicSlot, TrackFacts)> = player
            .shelf
            .iter()
            .filter_map(|(slot, s)| match s {
                Shelf::Ready(_, facts) => Some((*slot, *facts)),
                Shelf::Waiting(_) => None,
            })
            .collect();
        for (slot, facts) in ready {
            println!("{slot:?} {facts:?}");
            // Come in shortly before the end and watch the handover.
            player.left_at.insert(slot, facts.end - 5.0);
            let (mut both, mut stepped, mut slowest) = (false, false, Duration::ZERO);
            for _ in 0..140 {
                let order = TrackOrder { slot: Some(slot), level: 0.0, rate: None, dt: 0.05, tween: Tween::default() };
                let before = std::time::Instant::now();
                player.update(&mut manager, &order);
                slowest = slowest.max(before.elapsed());
                both |= player.voices.len() == 2;
                stepped |= both
                    && player.voices.iter().any(|v| v.goal > 0.0 && v.handle.position() < facts.start + 6.0);
                std::thread::sleep(Duration::from_millis(50));
            }
            println!("  slowest update {slowest:?}");
            assert!(both && stepped && player.has(slot), "{slot:?} did not loop");
            player.cut();
        }
    }

    #[test]
    fn missing_and_broken_files_are_forgotten() {
        let folder = std::env::temp_dir().join(format!("uc_tracks_test_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("05_hide.mp3"), b"this is not music").unwrap();
        let mut player = TrackPlayer::load(&folder);
        assert!(player.has(MusicSlot::Hide) && !player.has(MusicSlot::Cafe));
        for _ in 0..200 {
            player.collect();
            if !player.has(MusicSlot::Hide) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!player.has(MusicSlot::Hide) && !player.sounding());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
