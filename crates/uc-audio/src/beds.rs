//! Places you can hear: the café, the street by day, the hush before the Rift, a crowd running.
//!
//! Every bed is one seamless loop. Notes, knocks and voices wrap around the seam, and all
//! steady tones complete whole cycles.

use std::f32::consts::TAU;

use kira::Frame;
use uc_core::MusicState;

use crate::{
    MUSIC_LOOP_SECS, MUSIC_SAMPLE_RATE, SynthNoise, box_note, drum, loop_hz, looped_wind,
};

/// Whether `state` is a place rather than music, so it follows the effects volume.
pub(crate) fn is_place(state: MusicState) -> bool {
    matches!(state, MusicState::Cafe | MusicState::Street | MusicState::Hush | MusicState::Panic)
}

fn loop_frames() -> usize {
    (MUSIC_LOOP_SECS * MUSIC_SAMPLE_RATE as f32) as usize
}

struct Crowd {
    voices: u32,
    /// Lowest and highest speaking pitch.
    pitch: (f32, f32),
    /// Syllables in one loop.
    syllables: u32,
    /// Share of syllables that are actually spoken.
    busy: f32,
    /// How far a syllable's pitch rises, as a share of itself. Shouting glides, talking hardly does.
    glide: f32,
}

/// Wordless voices: every syllable is a buzz shaped by two vowel resonances. Close enough to
/// speech to feel like people, and never an actual word.
fn babble(seed: u64, crowd: &Crowd) -> Vec<[f32; 2]> {
    let n = loop_frames();
    let mut out = vec![[0.0_f32; 2]; n];
    let slot = n / crowd.syllables as usize;
    for voice in 0..crowd.voices {
        let mut noise = SynthNoise::new(seed + voice as u64 * 7919);
        let mut random = || noise.next_signed() * 0.5 + 0.5;
        let base = crowd.pitch.0 + (crowd.pitch.1 - crowd.pitch.0) * random();
        let pan = 0.15 + 0.7 * random();
        let offset = (random() * slot as f32) as usize;
        for syllable in 0..crowd.syllables as usize {
            // Draw everything first, so a silent syllable does not change the ones after it.
            let (spoken, loud) = (random() < crowd.busy, 0.45 + 0.55 * random());
            let (tone, open, bright) = (random(), random(), random());
            if !spoken {
                continue;
            }
            let hz = base * (0.88 + 0.28 * tone);
            let (first, second) = (300.0 + 480.0 * open, 850.0 + 1300.0 * bright);
            let gain = |k: f32| {
                let near = |center: f32, width: f32| (-((hz * k - center) / width).powi(2)).exp();
                (near(first, 170.0) + 0.45 * near(second, 260.0) + 0.05) / k.sqrt()
            };
            let gains: [f32; 9] = std::array::from_fn(|i| gain(i as f32 + 1.0));
            for i in 0..slot {
                let x = i as f32 / slot as f32;
                let t = i as f32 / MUSIC_SAMPLE_RATE as f32;
                let secs = slot as f32 / MUSIC_SAMPLE_RATE as f32;
                // The integral of a pitch that rises by `glide` over the syllable.
                let cycles = hz * t * (1.0 + crowd.glide * 0.5 * t / secs);
                let shape = (std::f32::consts::PI * x).sin().powi(2) * loud;
                let buzz: f32 = gains
                    .iter()
                    .enumerate()
                    .map(|(k, g)| (TAU * cycles * (k as f32 + 1.0)).sin() * g)
                    .sum();
                let at = (syllable * slot + offset + i) % n;
                out[at][0] += buzz * shape * (1.0 - pan).sqrt();
                out[at][1] += buzz * shape * pan.sqrt();
            }
        }
    }
    out
}

/// Porcelain touching porcelain.
pub(crate) fn clink(age: f32, hz: f32) -> f32 {
    if age > 0.35 {
        return 0.0;
    }
    let env = (age * 1500.0).min(1.0) * (-age * 26.0).exp();
    ((TAU * hz * age).sin() + (TAU * hz * 1.58 * age).sin() * 0.6 + (TAU * hz * 2.41 * age).sin() * 0.3)
        * env
}

/// Plucked note of the small café radio. Thin on purpose: the speaker has no low end.
fn radio_note(age: f32, hz: f32, length: f32) -> f32 {
    let env = (age * 90.0).min(1.0) * (-age * 2.2 / length).exp();
    if env < 1.0e-3 {
        return 0.0;
    }
    let wobble = 1.0 + 0.002 * (TAU * 5.0 * age).sin();
    let p = TAU * hz * wobble * age;
    (p.sin() * 0.6 + (p * 2.0).sin() * 0.42 + (p * 3.0).sin() * 0.25 + (p * 4.0).sin() * 0.1) * env
}

/// A bird: two or three quick falling whistles.
fn bird(age: f32, hz: f32, calls: u32) -> f32 {
    let step = 0.13;
    let index = (age / step) as u32;
    if index >= calls {
        return 0.0;
    }
    let t = age - index as f32 * step;
    let env = (std::f32::consts::PI * (t / 0.09).min(1.0)).sin().max(0.0);
    let hz = hz * (1.0 + 0.06 * index as f32);
    (TAU * (hz * t - hz * 1.6 * t * t)).sin() * env
}

/// Adds a short sound at `start` seconds, wrapping around the end of the loop.
fn stamp(out: &mut [[f32; 2]], start: f32, secs: f32, gain: [f32; 2], sound: impl Fn(f32) -> f32) {
    let n = out.len();
    let first = (start.rem_euclid(MUSIC_LOOP_SECS) * MUSIC_SAMPLE_RATE as f32) as usize;
    for i in 0..((secs * MUSIC_SAMPLE_RATE as f32) as usize).min(n) {
        let value = sound(i as f32 / MUSIC_SAMPLE_RATE as f32);
        let frame = &mut out[(first + i) % n];
        frame[0] += value * gain[0];
        frame[1] += value * gain[1];
    }
}

/// The tune of the small café radio, one loop long.
fn waltz(out: &mut [[f32; 2]], level: f32) {
    // A slow waltz on a bad speaker: (beat out of 24, pitch, length in beats).
    const TUNE: [(f32, f32, f32); 14] = [
        (0.0, 659.26, 2.0), (2.0, 783.99, 1.0), (3.0, 739.99, 2.0), (5.0, 587.33, 1.0),
        (6.0, 659.26, 1.0), (7.0, 587.33, 1.0), (8.0, 493.88, 1.0), (9.0, 587.33, 3.0),
        (12.0, 659.26, 2.0), (14.0, 783.99, 1.0), (15.0, 880.0, 2.0), (17.0, 739.99, 1.0),
        (18.0, 783.99, 3.0), (21.0, 587.33, 3.0),
    ];
    const CHORDS: [[f32; 2]; 8] = [
        [392.0, 493.88], [369.99, 440.0], [392.0, 493.88], [369.99, 440.0],
        [392.0, 493.88], [440.0, 523.25], [392.0, 493.88], [369.99, 440.0],
    ];
    let beat = MUSIC_LOOP_SECS / 24.0;
    for (start, hz, length) in TUNE {
        let secs = 3.2 * length * beat;
        stamp(out, start * beat, secs, [0.052 * level, 0.082 * level], |a| radio_note(a, hz, length * beat));
    }
    for (bar, chord) in CHORDS.iter().enumerate() {
        for off in [1.0, 2.0] {
            for hz in chord {
                let at = (bar as f32 * 3.0 + off) * beat;
                stamp(out, at, 0.95, [0.015 * level, 0.024 * level], |a| radio_note(a, *hz, 0.3));
            }
        }
    }
}

/// A loop laid over the place or the music, with its own level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    /// Fridges and an extractor fan.
    Kitchen,
    /// Somebody's radio behind a wall.
    NeighbourRadio,
    /// A city under attack: wind, far blows, a far siren.
    City,
    /// The player's own heart.
    Heart,
    /// Air rushing past the ears of someone running.
    RunWind,
    /// The café radio, when no music track plays there.
    Tune,
    /// A lullaby on soft keys for a safe room, when no music track plays there.
    SafeRoom,
}

pub(crate) const ALL_LAYERS: [Layer; 7] = [
    Layer::Kitchen,
    Layer::NeighbourRadio,
    Layer::City,
    Layer::Heart,
    Layer::RunWind,
    Layer::Tune,
    Layer::SafeRoom,
];

/// A wall between the ear and the sound, for a loop that has already been put together.
fn muffle(out: &mut [[f32; 2]], cutoff: f32) {
    let (mut a, mut b) = ([0.0_f32; 2], [0.0_f32; 2]);
    let clear = out.to_vec();
    // The first round only settles the filter, so the seam stays silent.
    for (i, frame) in clear.iter().chain(&clear).enumerate() {
        for side in 0..2 {
            a[side] += cutoff * (frame[side] - a[side]);
            b[side] += cutoff * (a[side] - b[side]);
        }
        if i >= clear.len() {
            out[i - clear.len()] = b;
        }
    }
}

pub(crate) fn synthesize_layer(layer: Layer) -> Vec<Frame> {
    let n = loop_frames();
    let seed = 0x9101 + layer as u64 * 211;
    let time = |i: usize| i as f32 / MUSIC_SAMPLE_RATE as f32;
    let tone = |hz: f32, t: f32| (TAU * loop_hz(hz) * t).sin();
    let slow = |t: f32, cycles: f32| 0.5 + 0.5 * (TAU * cycles * t / MUSIC_LOOP_SECS).sin();
    let mut out = vec![[0.0_f32; 2]; n];
    let level = match layer {
        Layer::Kitchen => {
            let fan = looped_wind(seed, 0.05, n);
            for (i, frame) in out.iter_mut().enumerate() {
                let t = time(i);
                let hum = tone(50.0, t) * 0.08 + tone(100.0, t) * 0.07 + tone(150.0, t) * 0.025;
                let fridge = tone(118.0, t) * 0.03 * slow(t, 1.0);
                frame[0] = hum + fridge * 1.6 + fan[i] * 0.55;
                frame[1] = hum + fridge * 0.4 + fan[i] * 0.62;
            }
            1.0
        }
        Layer::NeighbourRadio => {
            waltz(&mut out, 2.0);
            muffle(&mut out, 0.16);
            2.6
        }
        Layer::City => {
            let wind = looped_wind(seed, 0.02, n);
            let swing = 2.0 / MUSIC_LOOP_SECS;
            for (i, frame) in out.iter_mut().enumerate() {
                let t = time(i);
                let cycles = loop_hz(410.0) * t - 90.0 / (TAU * swing) * ((TAU * swing * t).cos() - 1.0);
                let siren = (TAU * cycles).sin() * 0.012 * (0.5 + slow(t, 1.0));
                frame[0] = wind[i] * (0.7 + 0.5 * slow(t, 2.0)) + siren;
                frame[1] = wind[i] * (0.7 + 0.5 * slow(t, 3.0)) + siren * 0.6;
            }
            for (at, side) in [(2.3, 0.2), (3.1, 0.25), (8.6, 0.8), (13.7, 0.5)] {
                stamp(&mut out, at, 1.6, [0.30 * (1.0 - side), 0.30 * side], |a| drum(a, 34.0, 3.0));
            }
            1.5
        }
        Layer::Heart => {
            for beat in 0..18 {
                let at = beat as f32 * MUSIC_LOOP_SECS / 18.0;
                stamp(&mut out, at, 0.4, [0.55, 0.55], |a| drum(a, 44.0, 15.0));
                stamp(&mut out, at + 0.24, 0.4, [0.36, 0.36], |a| drum(a, 52.0, 18.0));
            }
            1.0
        }
        Layer::RunWind => {
            let (low, high) = (looped_wind(seed, 0.05, n), looped_wind(seed + 3, 0.30, n));
            for (i, frame) in out.iter_mut().enumerate() {
                let t = time(i);
                frame[0] = low[i] * (0.8 + 0.5 * slow(t, 7.0)) + high[i] * 0.16;
                frame[1] = low[i] * (0.8 + 0.5 * slow(t, 9.0)) + high[i] * 0.16;
            }
            1.2
        }
        Layer::Tune => {
            waltz(&mut out, 1.0);
            2.6
        }
        Layer::SafeRoom => {
            const KEYS: [(f32, f32); 12] = [
                (0.0, 329.63), (1.5, 392.0), (2.0, 440.0), (4.0, 392.0), (5.5, 329.63), (6.0, 293.66),
                (8.0, 261.63), (9.5, 329.63), (10.0, 392.0), (12.0, 293.66), (13.5, 246.94), (14.0, 261.63),
            ];
            const BASS: [f32; 4] = [110.0, 87.31, 130.81, 98.0];
            let hiss = looped_wind(seed, 0.35, n);
            for (i, frame) in out.iter_mut().enumerate() {
                *frame = [hiss[i] * 0.05; 2];
            }
            for (at, hz) in KEYS {
                stamp(&mut out, at, 4.0, [0.10, 0.08], |a| box_note(a, hz));
            }
            for (bar, hz) in BASS.iter().enumerate() {
                let at = bar as f32 * MUSIC_LOOP_SECS / 4.0;
                stamp(&mut out, at, 4.6, [0.07, 0.09], |a| {
                    let env = (a / 1.2).min(1.0) * ((4.6 - a) / 1.4).clamp(0.0, 1.0);
                    ((TAU * hz * a).sin() + (TAU * hz * 1.5 * a).sin() * 0.4) * env
                });
            }
            1.6
        }
    };
    let limit = |v: f32| (v * level * 1.5).tanh() * 0.62;
    out.into_iter().map(|[l, r]| Frame::new(limit(l), limit(r))).collect()
}

pub(crate) fn synthesize_bed(state: MusicState) -> Vec<Frame> {
    let n = loop_frames();
    let seed = 0x7001 + state as u64 * 131;
    let mut noise = SynthNoise::new(seed);
    // Events spread over the loop: (second, 0..1 for variety).
    let mut events = |count: usize| -> Vec<(f32, f32)> {
        (0..count)
            .map(|i| {
                let spread = (i as f32 + 0.5 + noise.next_signed() * 0.42) / count as f32;
                (spread * MUSIC_LOOP_SECS, noise.next_signed() * 0.5 + 0.5)
            })
            .collect()
    };
    let slow = |t: f32, cycles: f32, phase: f32| {
        0.5 + 0.5 * (TAU * (cycles * t / MUSIC_LOOP_SECS + phase)).sin()
    };
    let mut out = vec![[0.0_f32; 2]; n];
    let level = match state {
        MusicState::Cafe => {
            let talk = babble(seed, &Crowd {
                voices: 6,
                pitch: (105.0, 235.0),
                syllables: 74,
                busy: 0.5,
                glide: 0.05,
            });
            let room = looped_wind(seed, 0.05, n);
            for (i, frame) in out.iter_mut().enumerate() {
                let murmur = 0.075 + 0.035 * slow(i as f32 / MUSIC_SAMPLE_RATE as f32, 2.0, 0.2);
                frame[0] = talk[i][0] * murmur + room[i] * 0.35;
                frame[1] = talk[i][1] * murmur + room[i] * 0.31;
            }
            for (at, kind) in events(11) {
                let loud = 0.05 + 0.05 * kind;
                let gain = [loud * kind, loud * (1.0 - kind)];
                stamp(&mut out, at, 0.35, gain, |age| clink(age, 1900.0 + 1500.0 * kind));
            }
            2.6
        }
        MusicState::Street => {
            let talk = babble(seed, &Crowd {
                voices: 4,
                pitch: (110.0, 240.0),
                syllables: 70,
                busy: 0.3,
                glide: 0.06,
            });
            let wind = looped_wind(seed, 0.035, n);
            let traffic = looped_wind(seed + 5, 0.012, n);
            for (i, frame) in out.iter_mut().enumerate() {
                let t = i as f32 / MUSIC_SAMPLE_RATE as f32;
                // A tram passes far away.
                let tram = slow(t, 1.0, 0.0).powi(4);
                let hum = (TAU * loop_hz(98.0) * t).sin() + (TAU * loop_hz(147.0) * t).sin() * 0.5;
                let rumble = traffic[i] * (0.9 + 1.4 * tram) + hum * 0.035 * tram;
                frame[0] = wind[i] * (0.35 + 0.35 * slow(t, 2.0, 0.1)) + rumble + talk[i][0] * 0.04;
                frame[1] = wind[i] * (0.35 + 0.35 * slow(t, 2.0, 0.45)) + rumble * 0.9 + talk[i][1] * 0.04;
            }
            for at in [4.0, 4.42] {
                stamp(&mut out, at, 5.0, [0.018, 0.028], |age| box_note(age, 1318.5));
            }
            for (at, kind) in events(9) {
                let gain = [0.030 * (1.0 - kind), 0.030 * kind];
                stamp(&mut out, at, 0.6, gain, |age| bird(age, 2700.0 + 1500.0 * kind, 2 + (kind * 2.9) as u32));
            }
            // Heels on paving somewhere near.
            for (at, kind) in events(20) {
                stamp(&mut out, at, 0.2, [0.05 * kind, 0.05 * (1.0 - kind)], |age| {
                    drum(age, 95.0 + 40.0 * kind, 48.0)
                });
            }
            1.6
        }
        MusicState::Hush => {
            let air = looped_wind(seed, 0.008, n);
            for (i, frame) in out.iter_mut().enumerate() {
                let t = i as f32 / MUSIC_SAMPLE_RATE as f32;
                // Two tones too close together: the ear feels a pressure more than a sound.
                let low = (TAU * loop_hz(36.0) * t).sin() + (TAU * loop_hz(37.5) * t).sin();
                let ear = (TAU * loop_hz(5100.0) * t).sin() * 0.006 * slow(t, 1.0, 0.0);
                frame[0] = low * 0.06 + air[i] * 0.5 + ear;
                frame[1] = low * 0.06 + air[i] * 0.4 - ear;
            }
            0.45
        }
        MusicState::Panic => {
            let shouts = babble(seed, &Crowd {
                voices: 9,
                pitch: (190.0, 470.0),
                syllables: 38,
                busy: 0.42,
                glide: 0.35,
            });
            let wind = looped_wind(seed, 0.06, n);
            // 470 Hz swinging by 150 Hz four times a loop.
            let swing = 4.0 / MUSIC_LOOP_SECS;
            for (i, frame) in out.iter_mut().enumerate() {
                let t = i as f32 / MUSIC_SAMPLE_RATE as f32;
                let cycles = loop_hz(470.0) * t - 150.0 / (TAU * swing) * ((TAU * swing * t).cos() - 1.0);
                let siren = ((TAU * cycles).sin() + (TAU * cycles * 2.0).sin() * 0.3) * 0.030;
                let shared = drum(t.rem_euclid(0.5), 48.0, 13.0) * 0.30 + wind[i] * 0.45;
                frame[0] = shouts[i][0] * 0.105 + shared + siren;
                frame[1] = shouts[i][1] * 0.105 + shared + siren * 0.7;
            }
            for (at, kind) in events(130) {
                stamp(&mut out, at, 0.27, [0.13 * kind, 0.13 * (1.0 - kind)], |age| {
                    drum(age, 70.0 + 60.0 * kind, 34.0)
                });
            }
            2.0
        }
        _ => return Vec::new(),
    };
    // The same gentle limiter the music uses.
    let limit = |v: f32| (v * level * 1.5).tanh() * 0.62;
    out.into_iter().map(|[l, r]| Frame::new(limit(l), limit(r))).collect()
}
