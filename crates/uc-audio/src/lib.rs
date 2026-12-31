//! 3D spatial audio, adaptive music state crossfading, and proximity silence ducking.

use std::{collections::BTreeMap, f32::consts::TAU, time::Duration};

use kira::{
    Frame,
    manager::{AudioManager, AudioManagerSettings, backend::DefaultBackend},
    sound::static_sound::{StaticSoundData, StaticSoundHandle, StaticSoundSettings},
    tween::Tween,
};
use serde::{Deserialize, Serialize};
use uc_core::{AudioCue, MusicState, Vec3};

const SAMPLE_RATE: u32 = 44_100;
const DISTANCE_ATTENUATION_FACTOR: f32 = 0.12;
const MUSIC_CROSSFADE_RATE: f32 = 2.0;
const SILENCE_DUCK_RADIUS: f32 = 7.5;
const MIN_DUCK_GAIN: f32 = 0.08;
const DUCK_SMOOTH_RATE: f32 = 3.0;
const BASE_MUSIC_GAIN: f64 = 0.35;
const DRONE_DURATION_SECS: f32 = 2.0;

const ALL_MUSIC_STATES: [MusicState; 5] = [
    MusicState::Calm,
    MusicState::Suspicion,
    MusicState::Chase,
    MusicState::Relief,
    MusicState::Death,
];

const ALL_AUDIO_CUES: [AudioCue; 14] = [
    AudioCue::FootstepStone,
    AudioCue::FootstepWood,
    AudioCue::BellRing,
    AudioCue::OilIgnite,
    AudioCue::FireCrackle,
    AudioCue::RopeSnap,
    AudioCue::LogCrash,
    AudioCue::CrateSmash,
    AudioCue::MonsterSniff,
    AudioCue::MonsterGrowl,
    AudioCue::PlayerStrike,
    AudioCue::PlayerHit,
    AudioCue::RemnantStitch,
    AudioCue::GateOpen,
];

/// Capability trait for 3D sound playback and adaptive music control.
pub trait AudioSink {
    fn play_3d(&mut self, cue: AudioCue, pos: Vec3, volume: f32, pitch_jitter: f32);
    fn set_listener(&mut self, pos: Vec3, forward: Vec3, right: Vec3);
    fn set_music_state(&mut self, state: MusicState, nearest_monster_dist: f32);
    fn update(&mut self, dt: f32);
}

/// Optional external audio file overrides so third-party or studio assets drop in cleanly.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct AudioManifest {
    pub cues: BTreeMap<AudioCue, String>,
    pub music: BTreeMap<MusicState, String>,
}

/// Snapshot of a played 3D sound recorded by [`HeadlessAudioSink`].
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedSound {
    pub cue: AudioCue,
    pub position: Vec3,
    pub volume: f32,
    pub pan: f32,
    pub attenuation: f32,
}

/// Deterministic, hardware-free [`AudioSink`] used for tests, headless sims, and telemetry.
#[derive(Clone, Debug)]
pub struct HeadlessAudioSink {
    listener_pos: Vec3,
    listener_forward: Vec3,
    listener_right: Vec3,
    played_events: Vec<RecordedSound>,
    target_music_state: MusicState,
    music_weights: BTreeMap<MusicState, f32>,
    music_duck_gain: f32,
    nearest_monster_dist: f32,
}

impl Default for HeadlessAudioSink {
    fn default() -> Self {
        let mut music_weights = BTreeMap::new();
        for state in ALL_MUSIC_STATES {
            music_weights.insert(state, if state == MusicState::Calm { 1.0 } else { 0.0 });
        }
        Self {
            listener_pos: Vec3::ZERO,
            listener_forward: Vec3::NEG_Z,
            listener_right: Vec3::X,
            played_events: Vec::new(),
            target_music_state: MusicState::Calm,
            music_weights,
            music_duck_gain: 1.0,
            nearest_monster_dist: f32::INFINITY,
        }
    }
}

impl HeadlessAudioSink {
    /// Creates a headless audio sink initialized at the origin with `Calm` music active.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the current crossfade weight (`[0.0, 1.0]`) for the given music state.
    pub fn music_weight(&self, state: MusicState) -> f32 {
        self.music_weights.get(&state).copied().unwrap_or(0.0)
    }

    /// Returns the current proximity-silence ducking multiplier applied to music.
    pub fn music_duck_gain(&self) -> f32 {
        self.music_duck_gain
    }

    /// Returns the active target music state being crossfaded toward.
    pub fn target_music_state(&self) -> MusicState {
        self.target_music_state
    }

    /// Returns all recorded 3D sound events since creation or the last [`Self::clear_events`].
    pub fn played_events(&self) -> &[RecordedSound] {
        &self.played_events
    }

    /// Clears recorded 3D sound events.
    pub fn clear_events(&mut self) {
        self.played_events.clear();
    }

    fn compute_spatial(&self, pos: Vec3) -> (f32, f32) {
        let offset = pos - self.listener_pos;
        let dist = offset.length();
        let dir = if dist > 1.0e-5 {
            offset / dist
        } else {
            Vec3::ZERO
        };
        let pan = dir.dot(self.listener_right).clamp(-1.0, 1.0);
        let attenuation = (1.0 / (1.0 + dist * DISTANCE_ATTENUATION_FACTOR)).clamp(0.0, 1.0);
        (pan, attenuation)
    }
}

impl AudioSink for HeadlessAudioSink {
    fn play_3d(&mut self, cue: AudioCue, pos: Vec3, volume: f32, _pitch_jitter: f32) {
        let (pan, attenuation) = self.compute_spatial(pos);
        self.played_events.push(RecordedSound {
            cue,
            position: pos,
            volume: volume.max(0.0),
            pan,
            attenuation,
        });
    }

    fn set_listener(&mut self, pos: Vec3, forward: Vec3, right: Vec3) {
        self.listener_pos = pos;
        self.listener_forward = if forward.length_squared() > 1.0e-6 {
            forward.normalize()
        } else {
            Vec3::NEG_Z
        };
        self.listener_right = if right.length_squared() > 1.0e-6 {
            right.normalize()
        } else {
            Vec3::X
        };
    }

    fn set_music_state(&mut self, state: MusicState, nearest_monster_dist: f32) {
        self.target_music_state = state;
        self.nearest_monster_dist = nearest_monster_dist.max(0.0);
    }

    fn update(&mut self, dt: f32) {
        let dt = dt.max(0.0);
        let fade_step = (MUSIC_CROSSFADE_RATE * dt).clamp(0.0, 1.0);
        for state in ALL_MUSIC_STATES {
            let target = if state == self.target_music_state {
                1.0
            } else {
                0.0
            };
            let entry = self.music_weights.entry(state).or_insert(0.0);
            *entry = move_toward(*entry, target, fade_step);
        }

        let target_duck = if self.nearest_monster_dist < SILENCE_DUCK_RADIUS {
            (self.nearest_monster_dist / SILENCE_DUCK_RADIUS).clamp(MIN_DUCK_GAIN, 1.0)
        } else {
            1.0
        };
        let duck_step = (DUCK_SMOOTH_RATE * dt).clamp(0.0, 1.0);
        self.music_duck_gain = move_toward(self.music_duck_gain, target_duck, duck_step);
    }
}

/// Real-time Kira audio backend with procedural fallback synthesis and graceful headless fallback.
pub struct KiraAudioEngine {
    manager: Option<AudioManager>,
    tracker: HeadlessAudioSink,
    cue_sounds: BTreeMap<AudioCue, StaticSoundData>,
    music_handles: BTreeMap<MusicState, StaticSoundHandle>,
}

impl KiraAudioEngine {
    /// Initializes Kira if an audio output device is available, otherwise enters silent mode.
    ///
    /// Any cue or music entry in `manifest` that loads successfully overrides the built-in
    /// procedural synthesizer; missing or unreadable paths fall back silently.
    pub fn new(manifest: Option<&AudioManifest>) -> Self {
        let mut manager = AudioManager::<DefaultBackend>::new(AudioManagerSettings::default()).ok();
        let tracker = HeadlessAudioSink::new();
        let mut cue_sounds = BTreeMap::new();
        let mut music_handles = BTreeMap::new();

        if let Some(ref mut mgr) = manager {
            for cue in ALL_AUDIO_CUES {
                let loaded = manifest
                    .and_then(|m| m.cues.get(&cue))
                    .and_then(|path| StaticSoundData::from_file(path).ok());
                let sound = loaded.unwrap_or_else(|| synthesize_cue(cue));
                cue_sounds.insert(cue, sound);
            }

            for state in ALL_MUSIC_STATES {
                let loaded = manifest
                    .and_then(|m| m.music.get(&state))
                    .and_then(|path| StaticSoundData::from_file(path).ok());
                let initial_gain = BASE_MUSIC_GAIN * (tracker.music_weight(state) as f64);
                let data = loaded
                    .unwrap_or_else(|| synthesize_music_drone(state))
                    .loop_region(0.0..)
                    .volume(initial_gain);
                if let Ok(handle) = mgr.play(data) {
                    music_handles.insert(state, handle);
                }
            }
        }

        Self {
            manager,
            tracker,
            cue_sounds,
            music_handles,
        }
    }

    /// Returns `true` if a live hardware audio output device was opened successfully.
    pub fn is_hardware_active(&self) -> bool {
        self.manager.is_some()
    }

    /// Returns the internal spatial/music state tracker for diagnostics.
    pub fn tracker(&self) -> &HeadlessAudioSink {
        &self.tracker
    }
}

impl AudioSink for KiraAudioEngine {
    fn play_3d(&mut self, cue: AudioCue, pos: Vec3, volume: f32, pitch_jitter: f32) {
        self.tracker.play_3d(cue, pos, volume, pitch_jitter);
        let Some(ref mut mgr) = self.manager else {
            return;
        };
        let Some(base_sound) = self.cue_sounds.get(&cue) else {
            return;
        };
        let (pan, attenuation) = self.tracker.compute_spatial(pos);
        let effective_volume = (volume.max(0.0) * attenuation).clamp(0.0, 1.0) as f64;
        if effective_volume <= 1.0e-4 {
            return;
        }
        let kira_pan = ((pan as f64) * 0.5 + 0.5).clamp(0.0, 1.0);
        let rate = (1.0 + pitch_jitter as f64).clamp(0.5, 2.0);
        let data = base_sound
            .volume(effective_volume)
            .panning(kira_pan)
            .playback_rate(rate);
        let _ = mgr.play(data);
    }

    fn set_listener(&mut self, pos: Vec3, forward: Vec3, right: Vec3) {
        self.tracker.set_listener(pos, forward, right);
    }

    fn set_music_state(&mut self, state: MusicState, nearest_monster_dist: f32) {
        self.tracker.set_music_state(state, nearest_monster_dist);
    }

    fn update(&mut self, dt: f32) {
        self.tracker.update(dt);
        let duck = self.tracker.music_duck_gain() as f64;
        let tween = if dt > 0.0 {
            Tween {
                duration: Duration::from_secs_f32(dt.clamp(0.016, 0.25)),
                ..Default::default()
            }
        } else {
            Tween::default()
        };
        for (state, handle) in &mut self.music_handles {
            let weight = self.tracker.music_weight(*state) as f64;
            let gain = (BASE_MUSIC_GAIN * weight * duck).clamp(0.0, 1.0);
            handle.set_volume(gain, tween);
        }
    }
}

fn move_toward(current: f32, target: f32, max_delta: f32) -> f32 {
    if target > current {
        (current + max_delta).min(target)
    } else {
        (current - max_delta).max(target)
    }
}

/// Small deterministic xorshift64 noise source strictly for procedural PCM buffer synthesis.
struct SynthNoise(u64);

impl SynthNoise {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next_signed(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        let norm = (x >> 40) as f32 / ((1u32 << 24) as f32);
        norm * 2.0 - 1.0
    }
}

fn synthesize_cue(cue: AudioCue) -> StaticSoundData {
    let frames = match cue {
        AudioCue::FootstepStone => synth_footstep_stone(),
        AudioCue::FootstepWood => synth_footstep_wood(),
        AudioCue::BellRing => synth_bell_ring(),
        AudioCue::OilIgnite => synth_oil_ignite(),
        AudioCue::FireCrackle => synth_fire_crackle(),
        AudioCue::RopeSnap => synth_rope_snap(),
        AudioCue::LogCrash => synth_log_crash(),
        AudioCue::CrateSmash => synth_crate_smash(),
        AudioCue::MonsterSniff => synth_monster_sniff(),
        AudioCue::MonsterGrowl => synth_monster_growl(),
        AudioCue::PlayerStrike => synth_player_strike(),
        AudioCue::PlayerHit => synth_player_hit(),
        AudioCue::RemnantStitch => synth_remnant_stitch(),
        AudioCue::GateOpen => synth_gate_open(),
    };
    StaticSoundData {
        sample_rate: SAMPLE_RATE,
        frames: frames.into(),
        settings: StaticSoundSettings::new(),
        slice: None,
    }
}

fn frame_count(duration_secs: f32) -> usize {
    (duration_secs * SAMPLE_RATE as f32).round().max(1.0) as usize
}

fn fade_edge(t: f32, attack: f32, duration: f32) -> f32 {
    let a = if attack > 0.0 {
        (t / attack).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let tail = ((duration - t) / 0.01).clamp(0.0, 1.0);
    a * tail
}

fn synth_footstep_stone() -> Vec<Frame> {
    let dur = 0.11;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0x101);
    let mut lp = 0.0_f32;
    let mut phase = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let env = (-t * 36.0).exp() * fade_edge(t, 0.003, dur);
            let freq = 55.0 + 85.0 * (-t * 28.0).exp();
            phase += TAU * freq / SAMPLE_RATE as f32;
            let raw = noise.next_signed();
            lp += 0.25 * (raw - lp);
            let sample = (phase.sin() * 0.55 + lp * 0.45) * env * 0.65;
            Frame::from_mono(sample)
        })
        .collect()
}

fn synth_footstep_wood() -> Vec<Frame> {
    let dur = 0.12;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0x202);
    let mut phase_a = 0.0_f32;
    let mut phase_b = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let env = (-t * 30.0).exp() * fade_edge(t, 0.002, dur);
            let freq = 85.0 + 105.0 * (-t * 24.0).exp();
            phase_a += TAU * freq / SAMPLE_RATE as f32;
            phase_b += TAU * 320.0 / SAMPLE_RATE as f32;
            let tap = noise.next_signed() * (-t * 140.0).exp() * 0.35;
            let sample = (phase_a.sin() * 0.55 + phase_b.sin() * 0.22 + tap) * env * 0.6;
            Frame::from_mono(sample)
        })
        .collect()
}

fn synth_bell_ring() -> Vec<Frame> {
    let dur = 1.1;
    let n = frame_count(dur);
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let atk = fade_edge(t, 0.004, dur);
            let p1 = (TAU * 523.0 * t).sin() * (-t * 2.8).exp() * 0.42;
            let p2 = (TAU * 1046.0 * t).sin() * (-t * 4.5).exp() * 0.22;
            let p3 = (TAU * 1480.0 * t).sin() * (-t * 6.0).exp() * 0.18;
            let p4 = (TAU * 2210.0 * t).sin() * (-t * 8.5).exp() * 0.10;
            let beat = 0.9 + 0.1 * (TAU * 4.2 * t).sin();
            let left = (p1 + p2 + p3 * 0.9 + p4) * atk * beat * 0.7;
            let right = (p1 + p2 * 0.95 + p3 + p4 * 0.85) * atk * beat * 0.7;
            Frame::new(left, right)
        })
        .collect()
}

fn synth_oil_ignite() -> Vec<Frame> {
    let dur = 0.45;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0x404);
    let mut lp = 0.0_f32;
    let mut phase = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let whoosh_env = (t * 14.0).min(1.0) * (-t * 6.0).exp() * fade_edge(t, 0.008, dur);
            let cutoff = 0.06 + 0.45 * (-t * 5.0).exp();
            lp += cutoff * (noise.next_signed() - lp);
            let freq = 45.0 + 48.0 * (-t * 12.0).exp();
            phase += TAU * freq / SAMPLE_RATE as f32;
            let thump = phase.sin() * (-t * 14.0).exp() * 0.45;
            let sample = (lp * 0.8 + thump) * whoosh_env * 0.75;
            Frame::from_mono(sample)
        })
        .collect()
}

fn synth_fire_crackle() -> Vec<Frame> {
    let dur = 0.28;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0x505);
    let mut lp = 0.0_f32;
    let mut pop_env = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let raw = noise.next_signed();
            lp += 0.08 * (raw - lp);
            if raw > 0.965 {
                pop_env = 1.0;
            }
            pop_env *= 0.992;
            let env = fade_edge(t, 0.015, dur);
            let sample = (lp * 0.55 + raw * pop_env * 0.55) * env * 0.65;
            Frame::from_mono(sample)
        })
        .collect()
}

fn synth_rope_snap() -> Vec<Frame> {
    let dur = 0.18;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0x606);
    let mut phase = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let env = (-t * 22.0).exp() * fade_edge(t, 0.001, dur);
            let freq = 110.0 + 310.0 * (-t * 32.0).exp();
            phase += TAU * freq / SAMPLE_RATE as f32;
            let crack = noise.next_signed() * (-t * 75.0).exp() * 0.65;
            let twang = phase.sin() * 0.5;
            Frame::from_mono((crack + twang) * env * 0.72)
        })
        .collect()
}

fn synth_log_crash() -> Vec<Frame> {
    let dur = 0.65;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0x707);
    let mut lp = 0.0_f32;
    let mut phase = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let env = fade_edge(t, 0.004, dur);
            let freq = 30.0 + 68.0 * (-t * 14.0).exp();
            phase += TAU * freq / SAMPLE_RATE as f32;
            let boom = phase.sin() * (-t * 5.2).exp() * 0.7;
            let raw = noise.next_signed();
            lp += 0.18 * (raw - lp);
            let debris = lp * (-t * 4.5).exp() * 0.45;
            let wood = (TAU * 195.0 * t).sin() * (-t * 16.0).exp() * 0.25;
            Frame::from_mono((boom + debris + wood) * env * 0.78)
        })
        .collect()
}

fn synth_crate_smash() -> Vec<Frame> {
    let dur = 0.38;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0x808);
    let mut phase = 0.0_f32;
    let mut hp_prev = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let env = fade_edge(t, 0.002, dur);
            let raw = noise.next_signed();
            let hp = raw - hp_prev;
            hp_prev = raw * 0.7;
            let freq = 70.0 + 170.0 * (-t * 20.0).exp();
            phase += TAU * freq / SAMPLE_RATE as f32;
            let crunch = hp * (-t * 14.0).exp() * 0.55;
            let knock = phase.sin() * (-t * 18.0).exp() * 0.5;
            Frame::from_mono((crunch + knock) * env * 0.65)
        })
        .collect()
}

fn synth_monster_sniff() -> Vec<Frame> {
    let dur = 0.42;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0x909);
    let mut lp = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let p1 = (-(t - 0.11).powi(2) / 0.0045).exp();
            let p2 = (-(t - 0.29).powi(2) / 0.0055).exp();
            let breath_env = (p1 + p2 * 0.85) * fade_edge(t, 0.008, dur);
            let raw = noise.next_signed();
            lp += 0.22 * (raw - lp);
            let rasp = (TAU * 65.0 * t).sin() * 0.15;
            Frame::from_mono((lp * 0.75 + rasp) * breath_env * 0.65)
        })
        .collect()
}

fn synth_monster_growl() -> Vec<Frame> {
    let dur = 0.72;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0xA0A);
    let mut lp = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let env = (t * 12.0).min(1.0) * (-t * 2.4).exp() * fade_edge(t, 0.015, dur);
            let rattle = 0.65 + 0.35 * (TAU * 18.0 * t).sin();
            let voice = (TAU * 52.0 * t).sin() * 0.45
                + (TAU * 78.0 * t).sin() * 0.28
                + (TAU * 104.0 * t).sin() * 0.18;
            lp += 0.14 * (noise.next_signed() - lp);
            let sample = (voice * rattle + lp * 0.32) * env * 0.7;
            Frame::from_mono(sample)
        })
        .collect()
}

fn synth_player_strike() -> Vec<Frame> {
    let dur = 0.20;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0xB0B);
    let mut lp = 0.0_f32;
    let mut phase = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let env = fade_edge(t, 0.003, dur);
            let freq = 60.0 + 125.0 * (-t * 26.0).exp();
            phase += TAU * freq / SAMPLE_RATE as f32;
            lp += 0.3 * (noise.next_signed() - lp);
            let swoosh = lp * (-t * 18.0).exp() * 0.5;
            let thump = phase.sin() * (-t * 22.0).exp() * 0.55;
            Frame::from_mono((swoosh + thump) * env * 0.72)
        })
        .collect()
}

fn synth_player_hit() -> Vec<Frame> {
    let dur = 0.28;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0xC0C);
    let mut phase = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let env = fade_edge(t, 0.002, dur);
            let freq = 38.0 + 84.0 * (-t * 18.0).exp();
            phase += TAU * freq / SAMPLE_RATE as f32;
            let sub = phase.sin() * (-t * 10.0).exp() * 0.65;
            let bite = noise.next_signed() * (-t * 36.0).exp() * 0.45;
            Frame::from_mono((sub + bite) * env * 0.75)
        })
        .collect()
}

fn synth_remnant_stitch() -> Vec<Frame> {
    let dur = 0.85;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0xD0D);
    let mut lp = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let env = fade_edge(t, 0.01, dur);
            let s1 = (TAU * 440.0 * t).sin() * (-t * 3.5).exp() * 0.25;
            let t2 = (t - 0.09).max(0.0);
            let s2 = if t > 0.09 {
                (TAU * 659.25 * t2).sin() * (-t2 * 3.8).exp() * 0.22
            } else {
                0.0
            };
            let t3 = (t - 0.18).max(0.0);
            let s3 = if t > 0.18 {
                (TAU * 880.0 * t3).sin() * (-t3 * 4.2).exp() * 0.18
            } else {
                0.0
            };
            let t4 = (t - 0.27).max(0.0);
            let s4 = if t > 0.27 {
                (TAU * 1318.5 * t4).sin() * (-t4 * 5.0).exp() * 0.14
            } else {
                0.0
            };
            lp += 0.4 * (noise.next_signed() - lp);
            let thread = lp * (-(t - 0.15).powi(2) / 0.02).exp() * 0.12;
            let left = (s1 + s2 * 0.9 + s3 + s4 * 0.85 + thread) * env * 0.72;
            let right = (s1 * 0.9 + s2 + s3 * 0.85 + s4 + thread) * env * 0.72;
            Frame::new(left, right)
        })
        .collect()
}

fn synth_gate_open() -> Vec<Frame> {
    let dur = 0.95;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0xE0E);
    let mut lp = 0.0_f32;
    let mut p1 = 0.0_f32;
    let mut p2 = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let env =
                (t * 8.0).min(1.0) * fade_edge(t, 0.02, dur) * (1.0 - t / dur).max(0.0).powf(0.4);
            let creak_mod = 1.0 + 0.14 * (TAU * 2.5 * t).sin();
            p1 += TAU * 160.0 * creak_mod / SAMPLE_RATE as f32;
            p2 += TAU * 345.0 * creak_mod / SAMPLE_RATE as f32;
            let iron = (p1.sin() * 0.25 + p2.sin() * 0.18) * (0.65 + 0.35 * (TAU * 7.0 * t).sin());
            lp += 0.09 * (noise.next_signed() - lp);
            let scrape = lp * 0.48;
            Frame::from_mono((iron + scrape) * env * 0.68)
        })
        .collect()
}

/// Synthesizes a click-free stereo ambient drone loop for an adaptive [`MusicState`].
///
/// All frequencies are multiples of `0.5 Hz` so a `2.0 s` buffer completes an exact integer
/// number of cycles on the loop seam.
fn synthesize_music_drone(state: MusicState) -> StaticSoundData {
    let n = frame_count(DRONE_DURATION_SECS);
    let (f1, f2, f3, pulse_hz, amp) = match state {
        MusicState::Calm => (55.0_f32, 82.5_f32, 110.0_f32, 0.5_f32, 0.22_f32),
        MusicState::Suspicion => (55.0, 77.5, 116.5, 1.0, 0.24),
        MusicState::Chase => (65.0, 92.0, 130.0, 2.5, 0.28),
        MusicState::Relief => (65.5, 98.0, 131.0, 0.5, 0.20),
        MusicState::Death => (41.0, 61.5, 82.0, 0.5, 0.26),
    };
    let frames: Vec<Frame> = (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let pulse = 0.72 + 0.28 * (TAU * pulse_hz * t).sin();
            let base = (TAU * f1 * t).sin() * 0.50;
            let mid = (TAU * f2 * t).sin() * 0.30;
            let hi = (TAU * f3 * t).sin() * 0.20;
            let left = (base + mid * 0.92 + hi * 1.05) * pulse * amp;
            let right = (base + mid * 1.05 + hi * 0.88) * pulse * amp;
            Frame::new(left, right)
        })
        .collect();
    StaticSoundData {
        sample_rate: SAMPLE_RATE,
        frames: frames.into(),
        settings: StaticSoundSettings::new(),
        slice: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_pan_distinguishes_left_and_right() {
        let mut sink = HeadlessAudioSink::new();
        sink.set_listener(Vec3::ZERO, Vec3::NEG_Z, Vec3::X);

        sink.play_3d(AudioCue::BellRing, Vec3::new(-5.0, 0.0, 0.0), 0.8, 0.0);
        sink.play_3d(AudioCue::BellRing, Vec3::new(5.0, 0.0, 0.0), 0.8, 0.0);
        sink.play_3d(AudioCue::BellRing, Vec3::new(0.0, 0.0, -5.0), 0.8, 0.0);

        let events = sink.played_events();
        assert_eq!(events.len(), 3);
        assert!(events[0].pan < -0.99);
        assert!(events[1].pan > 0.99);
        assert!(events[2].pan.abs() < 1e-5);

        sink.clear_events();
        assert!(sink.played_events().is_empty());
    }

    #[test]
    fn distance_attenuation_falls_off_monotonically() {
        let mut sink = HeadlessAudioSink::new();
        sink.set_listener(Vec3::ZERO, Vec3::NEG_Z, Vec3::X);

        sink.play_3d(AudioCue::FootstepStone, Vec3::ZERO, 1.0, 0.0);
        sink.play_3d(AudioCue::FootstepStone, Vec3::new(0.0, 0.0, -10.0), 1.0, 0.0);
        sink.play_3d(AudioCue::FootstepStone, Vec3::new(0.0, 0.0, -30.0), 1.0, 0.0);

        let events = sink.played_events();
        assert!((events[0].attenuation - 1.0).abs() < 1e-5);
        assert!((events[1].attenuation - (1.0 / 2.2)).abs() < 1e-5);
        assert!(events[2].attenuation < events[1].attenuation);
        assert!(events[2].attenuation > 0.0);
    }

    #[test]
    fn adaptive_music_crossfades_calm_to_chase() {
        let mut sink = HeadlessAudioSink::new();
        assert!((sink.music_weight(MusicState::Calm) - 1.0).abs() < 1e-5);
        assert!((sink.music_weight(MusicState::Chase) - 0.0).abs() < 1e-5);
        assert_eq!(sink.target_music_state(), MusicState::Calm);

        sink.set_music_state(MusicState::Chase, 20.0);
        assert_eq!(sink.target_music_state(), MusicState::Chase);

        sink.update(0.25);
        assert!((sink.music_weight(MusicState::Calm) - 0.5).abs() < 1e-4);
        assert!((sink.music_weight(MusicState::Chase) - 0.5).abs() < 1e-4);

        sink.update(0.30);
        assert!((sink.music_weight(MusicState::Calm) - 0.0).abs() < 1e-5);
        assert!((sink.music_weight(MusicState::Chase) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn proximity_silence_ducks_music_when_monster_is_close() {
        let mut sink = HeadlessAudioSink::new();
        assert!((sink.music_duck_gain() - 1.0).abs() < 1e-5);

        sink.set_music_state(MusicState::Chase, 0.3);
        for _ in 0..30 {
            sink.update(1.0 / 60.0);
        }
        assert!(sink.music_duck_gain() < 0.15);
        assert!(sink.music_duck_gain() >= MIN_DUCK_GAIN);

        sink.set_music_state(MusicState::Chase, 15.0);
        for _ in 0..30 {
            sink.update(1.0 / 60.0);
        }
        assert!((sink.music_duck_gain() - 1.0).abs() < 1e-4);
    }

    #[test]
    fn procedural_buffers_are_finite_and_bounded() {
        for cue in ALL_AUDIO_CUES {
            let data = synthesize_cue(cue);
            assert!(!data.frames.is_empty());
            for frame in data.frames.iter() {
                assert!(frame.left.is_finite() && frame.right.is_finite());
                assert!(frame.left.abs() <= 1.0 && frame.right.abs() <= 1.0);
            }
        }
        for state in ALL_MUSIC_STATES {
            let data = synthesize_music_drone(state);
            assert!(!data.frames.is_empty());
            for frame in data.frames.iter() {
                assert!(frame.left.is_finite() && frame.right.is_finite());
                assert!(frame.left.abs() <= 1.0 && frame.right.abs() <= 1.0);
            }
        }
    }

    #[test]
    fn kira_engine_initializes_without_panicking_headless() {
        let manifest = AudioManifest::default();
        let mut engine = KiraAudioEngine::new(Some(&manifest));
        engine.set_listener(Vec3::ZERO, Vec3::NEG_Z, Vec3::X);
        engine.set_music_state(MusicState::Suspicion, 3.0);
        engine.play_3d(AudioCue::MonsterGrowl, Vec3::new(3.0, 0.0, 0.0), 0.7, 0.05);
        engine.update(0.1);
        assert_eq!(engine.tracker().target_music_state(), MusicState::Suspicion);
        assert_eq!(engine.tracker().played_events().len(), 1);
        let _ = engine.is_hardware_active();
    }
}
