//! 3D spatial audio, adaptive music state crossfading, and proximity silence ducking.

use std::{collections::BTreeMap, f32::consts::TAU, path::Path, time::Duration};

use kira::{
    Frame,
    effect::{
        filter::{FilterBuilder, FilterHandle},
        reverb::{ReverbBuilder, ReverbHandle},
    },
    manager::{AudioManager, AudioManagerSettings, backend::DefaultBackend},
    sound::static_sound::{StaticSoundData, StaticSoundHandle, StaticSoundSettings},
    track::{TrackBuilder, TrackHandle},
    tween::Tween,
};
use serde::{Deserialize, Serialize};
use uc_core::{AudioCue, MusicSlot, MusicState, Vec3};

mod beds;
mod tracks;

pub use beds::Layer;
use tracks::{CHANGE_SECS, TrackOrder, TrackPlayer};

const SAMPLE_RATE: u32 = 44_100;
const DISTANCE_ATTENUATION_FACTOR: f32 = 0.12;
const MUSIC_CROSSFADE_RATE: f32 = 2.0;
const SILENCE_DUCK_RADIUS: f32 = 7.5;
const MIN_DUCK_GAIN: f32 = 0.08;
const DUCK_SMOOTH_RATE: f32 = 3.0;
const BASE_MUSIC_GAIN: f64 = 0.35;
/// Length of one music loop. Every pitch and rhythm below fits it a whole number of times.
const MUSIC_LOOP_SECS: f32 = 16.0;
/// Music is dark and low, so half the sample rate is enough and starts up twice as fast.
const MUSIC_SAMPLE_RATE: u32 = SAMPLE_RATE / 2;

const ALL_MUSIC_STATES: [MusicState; 9] = [
    MusicState::Calm,
    MusicState::Suspicion,
    MusicState::Chase,
    MusicState::Relief,
    MusicState::Death,
    MusicState::Cafe,
    MusicState::Street,
    MusicState::Hush,
    MusicState::Panic,
];

const ALL_AUDIO_CUES: [AudioCue; 34] = [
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
    AudioCue::RadioLullaby,
    AudioCue::SirenAlarm,
    AudioCue::RiftTearOpen,
    AudioCue::TailorStitch,
    AudioCue::HeartbeatContagion,
    AudioCue::DialogueClick,
    AudioCue::CupRattle,
    AudioCue::FireRoar,
    AudioCue::TutorialDone,
    AudioCue::BarsWhoosh,
    AudioCue::FootstepTile,
    AudioCue::FootstepMetal,
    AudioCue::GearRattle,
    AudioCue::Breath,
    AudioCue::DoorOpen,
    AudioCue::DoorSlam,
    AudioCue::PaperTurn,
    AudioCue::Drip,
    AudioCue::FarThud,
    AudioCue::FarScream,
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
    music_volume: f32,
    /// Level of places such as the café, which belong to the effects rather than the music.
    place_volume: f32,
    /// 1 at normal speed. Slow moments sound lower and a little further away.
    time_scale: f32,
    /// Playback speed the running loops were last given.
    loop_rate: f64,
    pitch_noise: SynthNoise,
    rooms: Option<Rooms>,
    /// How much of the sky is covered, 0 to 1, and how much the walls around answer.
    space: [f32; 2],
    /// The place heard while the simulation asks for music rather than a place.
    place: Option<MusicState>,
    /// Smoothed level of every built-in loop, 0 to 1.
    weights: BTreeMap<MusicState, f32>,
    layers: BTreeMap<Layer, LayerVoice>,
    slot: Option<MusicSlot>,
    /// Seconds in the current slot.
    slot_secs: f32,
    tracks: TrackPlayer,
    /// Somebody is speaking or explaining.
    ducked: bool,
    duck: f32,
}

struct LayerVoice {
    handle: Option<StaticSoundHandle>,
    wanted: f32,
    level: f32,
}

/// Ways a sound can reach the ear.
struct Rooms {
    /// Everything near: with the echo of the room.
    near: TrackHandle,
    echo: ReverbHandle,
    /// The street and the city: dull and quiet when heard from inside.
    outside: TrackHandle,
    window: FilterHandle,
    /// Anything with a wall in between.
    behind_wall: TrackHandle,
}

impl Rooms {
    fn new(manager: &mut AudioManager) -> Option<Self> {
        let mut near = TrackBuilder::new();
        let echo = near.add_effect(ReverbBuilder::new().feedback(0.55).damping(0.6).mix(0.0));
        let mut outside = TrackBuilder::new();
        let window = outside.add_effect(FilterBuilder::new().cutoff(OPEN_CUTOFF));
        let behind_wall = TrackBuilder::new().with_effect(FilterBuilder::new().cutoff(WALL_CUTOFF));
        Some(Self {
            near: manager.add_sub_track(near).ok()?,
            echo,
            outside: manager.add_sub_track(outside).ok()?,
            window,
            behind_wall: manager.add_sub_track(behind_wall).ok()?,
        })
    }
}

/// Cutoff of the street in the open, through the walls of a room, and of a sound behind a wall.
const OPEN_CUTOFF: f64 = 16_000.0;
const INDOOR_CUTOFF: f64 = 620.0;
const WALL_CUTOFF: f64 = 900.0;
/// Level left to the street inside, and to a cue behind a wall.
const INDOOR_LEVEL: f32 = 0.55;
const WALL_LEVEL: f32 = 0.7;
/// Level of the music while somebody speaks or a lesson is shown.
const SPEECH_DUCK: f32 = 0.45;

/// The built-in music for a part of the prologue without a track.
fn stand_in(slot: MusicSlot) -> (Option<MusicState>, Option<Layer>) {
    match slot {
        MusicSlot::Cafe | MusicSlot::SmallOne => (None, Some(Layer::Tune)),
        MusicSlot::Rift | MusicSlot::Run | MusicSlot::Chase => (Some(MusicState::Chase), None),
        MusicSlot::Hide | MusicSlot::Trap => (Some(MusicState::Suspicion), None),
        MusicSlot::SafeRoom => (None, Some(Layer::SafeRoom)),
        MusicSlot::Tailors => (Some(MusicState::Relief), None),
        MusicSlot::Threshold => (Some(MusicState::Calm), None),
    }
}

/// Level of built-in music after `secs` in one part: calm parts rest now and then, tense ones
/// swell and thin out, so a 16-second loop does not wear out over three minutes.
fn pace(slot: MusicSlot, secs: f32) -> f32 {
    let rest = tracks::rest_secs(slot);
    if rest > 0.0 {
        let round = tracks::PLAY_BEFORE_REST_SECS + rest;
        let left = tracks::PLAY_BEFORE_REST_SECS - secs % round;
        let fade_in = if secs < round { 1.0 } else { secs % round / 4.0 };
        (left / 4.0).min(fade_in).clamp(0.0, 1.0)
    } else {
        0.86 + 0.14 * (TAU * secs / 26.0).cos()
    }
}

/// How a near monster changes the music of a slot, and how loud the player's heart beats.
fn threat(slot: Option<MusicSlot>, distance: f32) -> (f32, f32) {
    let near = 1.0 - ((distance - 2.0) / 12.0).clamp(0.0, 1.0);
    match slot {
        // Hiding: the music holds its breath and the heart takes over.
        Some(MusicSlot::Hide) => (1.0 - 0.65 * near, near),
        // Chased: the closer it is, the louder it gets.
        Some(MusicSlot::Chase) => {
            (1.0 - 0.3 * ((distance - 6.0) / 20.0).clamp(0.0, 1.0), near * 0.5)
        }
        _ => (1.0, 0.0),
    }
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
        let mut layers = BTreeMap::new();
        let mut rooms = None;

        if let Some(ref mut mgr) = manager {
            rooms = Rooms::new(mgr);
            for cue in ALL_AUDIO_CUES {
                let loaded = manifest
                    .and_then(|m| m.cues.get(&cue))
                    .and_then(|path| StaticSoundData::from_file(path).ok());
                let sound = loaded.unwrap_or_else(|| synthesize_cue(cue));
                cue_sounds.insert(cue, sound);
            }

            let mut drones = synthesize_all_music();
            for state in ALL_MUSIC_STATES {
                let loaded = manifest
                    .and_then(|m| m.music.get(&state))
                    .and_then(|path| StaticSoundData::from_file(path).ok());
                let initial_gain = BASE_MUSIC_GAIN * (tracker.music_weight(state) as f64);
                let Some(data) = loaded.or_else(|| drones.remove(&state)) else {
                    continue;
                };
                let mut data = data
                    .loop_region(0.0..)
                    .volume(initial_gain);
                if let Some(rooms) = &rooms
                    && matches!(state, MusicState::Street | MusicState::Panic)
                {
                    data = data.output_destination(&rooms.outside);
                }
                if let Ok(handle) = mgr.play(data) {
                    music_handles.insert(state, handle);
                }
            }
            for (layer, data) in synthesize_all_layers() {
                let mut data = data.loop_region(0.0..).volume(0.0);
                if let Some(rooms) = &rooms
                    && layer == Layer::City
                {
                    data = data.output_destination(&rooms.outside);
                }
                let handle = mgr.play(data).ok();
                layers.insert(layer, LayerVoice { handle, wanted: 0.0, level: 0.0 });
            }
        }

        Self {
            manager,
            tracker,
            cue_sounds,
            music_handles,
            music_volume: 1.0,
            place_volume: 1.0,
            time_scale: 1.0,
            loop_rate: 1.0,
            pitch_noise: SynthNoise::new(0x5EED),
            rooms,
            space: [0.0; 2],
            place: None,
            weights: ALL_MUSIC_STATES
                .map(|s| (s, if s == MusicState::Calm { 1.0 } else { 0.0 }))
                .into(),
            layers,
            slot: None,
            slot_secs: 0.0,
            tracks: TrackPlayer::default(),
            ducked: false,
            duck: 1.0,
        }
    }

    /// Looks for the prologue's music tracks in `folder`, such as `01_cafe.mp3`. Every file is
    /// optional. Returns at once; the files are read in the background.
    pub fn load_tracks(&mut self, folder: &Path) {
        if self.manager.is_some() {
            self.tracks = TrackPlayer::load(folder);
        }
    }

    /// Picks the music of a part of the prologue. `None` follows the music state instead.
    pub fn set_music_slot(&mut self, slot: Option<MusicSlot>) {
        if self.slot != slot {
            self.slot = slot;
            self.slot_secs = 0.0;
        }
    }

    /// Keeps the music back while somebody speaks or a lesson is shown.
    pub fn set_music_duck(&mut self, on: bool) {
        self.ducked = on;
    }

    /// The place to hear while the simulation asks for music and not for a place itself.
    pub fn set_place(&mut self, place: Option<MusicState>) {
        self.place = place.filter(|p| beds::is_place(*p));
    }

    /// Sets the level (0..1) of a loop laid over everything. It fades there by itself.
    pub fn set_layer(&mut self, layer: Layer, level: f32) {
        if let Some(voice) = self.layers.get_mut(&layer) {
            voice.wanted = if level.is_finite() { level.clamp(0.0, 1.0) } else { 0.0 };
        }
    }

    /// Tells how enclosed the listener is: `indoors` dulls the street, `echo` adds the room.
    pub fn set_space(&mut self, indoors: f32, echo: f32) {
        self.space = [indoors, echo].map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 });
    }

    /// Sets the player's music level (0..1). Takes effect on the next `update`.
    pub fn set_music_volume(&mut self, volume: f32) {
        self.music_volume = volume.clamp(0.0, 1.0);
    }

    /// Plays an interface sound: same loudness everywhere, and never slowed down.
    pub fn play_ui(&mut self, cue: AudioCue, volume: f32) {
        if let (Some(manager), Some(sound)) = (&mut self.manager, self.cue_sounds.get(&cue))
            && volume > 1.0e-4
        {
            let _ = manager.play(sound.volume(volume.clamp(0.0, 1.0) as f64));
        }
    }

    /// Sets the level (0..1) of the places you hear, such as the café and the street.
    pub fn set_place_volume(&mut self, volume: f32) {
        self.place_volume = volume.clamp(0.0, 1.0);
    }

    /// Follows slowed time: everything sounds lower and slightly quieter below 1.
    pub fn set_time_scale(&mut self, scale: f32) {
        self.time_scale = if scale.is_finite() { scale.clamp(0.0, 1.0) } else { 1.0 };
    }

    /// Pitch of the sound at the current speed of time. Never as low as time itself is slow.
    fn slow_pitch(&self) -> f64 {
        0.68 + 0.32 * self.time_scale as f64
    }

    fn slow_level(&self) -> f64 {
        0.7 + 0.3 * self.time_scale as f64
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

impl KiraAudioEngine {
    /// Like `play_3d`. `pitch` is 1 for the sound as it is, and `walled` makes it dull, for a
    /// source with a wall in between.
    pub fn play_at(
        &mut self,
        cue: AudioCue,
        pos: Vec3,
        volume: f32,
        pitch: f32,
        pitch_jitter: f32,
        walled: bool,
    ) {
        self.tracker.play_3d(cue, pos, volume, pitch_jitter);
        let (slow_pitch, slow_level) = (self.slow_pitch(), self.slow_level());
        let Some(ref mut mgr) = self.manager else {
            return;
        };
        let Some(base_sound) = self.cue_sounds.get(&cue) else {
            return;
        };
        let (pan, attenuation) = self.tracker.compute_spatial(pos);
        let wall = if walled { WALL_LEVEL } else { 1.0 };
        let effective_volume =
            (volume.max(0.0) * attenuation * wall).clamp(0.0, 1.0) as f64 * slow_level;
        if effective_volume <= 1.0e-4 {
            return;
        }
        let kira_pan = ((pan as f64) * 0.5 + 0.5).clamp(0.0, 1.0);
        // Vary every repeat by up to +/- `pitch_jitter`, so footsteps never sound copied.
        let shift = self.pitch_noise.next_signed() * pitch_jitter;
        let rate = ((1.0 + shift as f64) * pitch as f64 * slow_pitch).clamp(0.4, 2.0);
        let mut data = base_sound
            .volume(effective_volume)
            .panning(kira_pan)
            .playback_rate(rate);
        if let Some(rooms) = &self.rooms {
            data = data.output_destination(if walled { &rooms.behind_wall } else { &rooms.near });
        }
        let _ = mgr.play(data);
    }
}

impl AudioSink for KiraAudioEngine {
    fn play_3d(&mut self, cue: AudioCue, pos: Vec3, volume: f32, pitch_jitter: f32) {
        self.play_at(cue, pos, volume, 1.0, pitch_jitter, false);
    }

    fn set_listener(&mut self, pos: Vec3, forward: Vec3, right: Vec3) {
        self.tracker.set_listener(pos, forward, right);
    }

    fn set_music_state(&mut self, state: MusicState, nearest_monster_dist: f32) {
        self.tracker.set_music_state(state, nearest_monster_dist);
    }

    fn update(&mut self, dt: f32) {
        self.tracker.update(dt);
        let dt = dt.max(0.0);
        let tween = if dt > 0.0 {
            Tween {
                duration: Duration::from_secs_f32(dt.clamp(0.016, 0.25)),
                ..Default::default()
            }
        } else {
            Tween::default()
        };
        let rate = self.slow_pitch();
        let new_rate = (rate - self.loop_rate).abs() > 0.004;
        if new_rate {
            self.loop_rate = rate;
        }

        // What should be heard: one place, and either a track, a stand-in for it or common music.
        let state = self.tracker.target_music_state();
        let hush = state == MusicState::Hush;
        let place = if beds::is_place(state) { Some(state) } else { self.place };
        self.slot_secs += dt;
        let slot = self.slot.filter(|_| !hush);
        let track = slot.filter(|s| self.tracks.has(*s));
        let (music, tune) = match slot {
            Some(_) if track.is_some() => (None, None),
            Some(slot) => stand_in(slot),
            None => (Some(state).filter(|s| !beds::is_place(*s)), None),
        };
        let (threat_gain, heart) = threat(slot, self.tracker.nearest_monster_dist);
        if hush {
            // A hard cut: the silence itself is the scare.
            self.tracks.cut();
        }

        let step = dt / CHANGE_SECS;
        for (state, weight) in &mut self.weights {
            let wanted = Some(*state) == place || Some(*state) == music;
            *weight = if hush && !beds::is_place(*state) {
                0.0
            } else {
                move_toward(*weight, if wanted { 1.0 } else { 0.0 }, step)
            };
        }
        let duck = if self.ducked { SPEECH_DUCK } else { 1.0 };
        self.duck = move_toward(self.duck, duck, dt * 2.4);

        // Common music falls silent near a monster. A slot has its own rule for that.
        let near = match slot {
            None => self.tracker.music_duck_gain(),
            Some(_) => threat_gain,
        };
        let level = BASE_MUSIC_GAIN * self.slow_level();
        let track_level = level * (near * self.duck * self.music_volume) as f64;
        let pace = slot.map_or(1.0, |slot| pace(slot, self.slot_secs)) as f64;
        let music_level = track_level * pace;
        let place_level = level * self.place_volume as f64;
        for (state, handle) in &mut self.music_handles {
            let weight = self.weights.get(state).copied().unwrap_or(0.0) as f64;
            let volume = if beds::is_place(*state) { place_level } else { music_level };
            handle.set_volume((volume * weight).clamp(0.0, 1.0), tween);
            if new_rate {
                handle.set_playback_rate(rate, tween);
            }
        }
        for (layer, voice) in &mut self.layers {
            let is_music = matches!(layer, Layer::Tune | Layer::SafeRoom);
            let wanted = match layer {
                _ if is_music && tune == Some(*layer) => 1.0,
                _ if is_music => 0.0,
                Layer::Heart => voice.wanted.max(heart),
                _ => voice.wanted,
            };
            // Wind at the ears and the heart belong to the body and answer faster than a room.
            let quick = if matches!(layer, Layer::RunWind | Layer::Heart) { 2.0 } else { 1.0 };
            voice.level = if hush && is_music {
                0.0
            } else {
                move_toward(voice.level, wanted, step * quick)
            };
            let volume = if is_music { music_level } else { place_level };
            if let Some(handle) = &mut voice.handle {
                handle.set_volume((volume * voice.level as f64).clamp(0.0, 1.0), tween);
                if new_rate {
                    handle.set_playback_rate(rate, tween);
                }
            }
        }
        if let Some(manager) = &mut self.manager {
            let rate = new_rate.then_some(rate);
            let order = TrackOrder { slot: track, level: track_level, rate, dt, tween };
            self.tracks.update(manager, &order);
        }
        if let Some(rooms) = &mut self.rooms {
            let [indoors, echo] = self.space;
            let cutoff = OPEN_CUTOFF * (INDOOR_CUTOFF / OPEN_CUTOFF).powf(indoors as f64);
            rooms.window.set_cutoff(cutoff, tween);
            rooms.outside.set_volume((1.0 - (1.0 - INDOOR_LEVEL) * indoors) as f64, tween);
            rooms.echo.set_mix((echo * 0.22) as f64, tween);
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
        AudioCue::RadioLullaby => synth_radio_lullaby(),
        AudioCue::SirenAlarm => synth_siren_alarm(),
        AudioCue::RiftTearOpen => synth_rift_tear_open(),
        AudioCue::TailorStitch => synth_tailor_stitch(),
        AudioCue::HeartbeatContagion => synth_heartbeat_contagion(),
        AudioCue::DialogueClick => synth_dialogue_click(),
        AudioCue::CupRattle => synth_cup_rattle(),
        AudioCue::FireRoar => synth_fire_roar(),
        AudioCue::TutorialDone => synth_tutorial_done(),
        AudioCue::BarsWhoosh => synth_bars_whoosh(),
        AudioCue::FootstepTile => synth_footstep_tile(),
        AudioCue::FootstepMetal => synth_footstep_metal(),
        AudioCue::GearRattle => synth_gear_rattle(),
        AudioCue::Breath => synth_breath(),
        AudioCue::DoorOpen => synth_door_open(),
        AudioCue::DoorSlam => synth_door_slam(),
        AudioCue::PaperTurn => synth_paper_turn(),
        AudioCue::Drip => synth_drip(),
        AudioCue::FarThud => synth_far_thud(),
        AudioCue::FarScream => synth_far_scream(),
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

fn synth_radio_lullaby() -> Vec<Frame> {
    let dur = 1.6;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0xF101);
    let mut bp = 0.0_f32;
    let mut lp = 0.0_f32;
    // Sparse minor-key lullaby motif: A4 -> C5 -> B4 -> G4
    let notes = [(0.08, 440.0_f32), (0.48, 523.25), (0.86, 493.88), (1.18, 392.0)];
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let raw = noise.next_signed();
            lp += 0.14 * (raw - lp);
            bp += 0.04 * (lp - bp);
            let static_hiss = (lp - bp) * 0.16;
            let mut melody = 0.0_f32;
            for &(start, freq) in &notes {
                if t >= start {
                    let nt = t - start;
                    let n_env = (nt * 40.0).min(1.0) * (-nt * 4.5).exp();
                    melody += ((TAU * freq * nt).sin() * 0.72 + (TAU * freq * 2.0 * nt).sin() * 0.16)
                        * n_env
                        * 0.34;
                }
            }
            let env = fade_edge(t, 0.02, dur);
            let sample = (melody + static_hiss) * env * 0.72;
            Frame::from_mono(sample.clamp(-1.0, 1.0))
        })
        .collect()
}

fn synth_siren_alarm() -> Vec<Frame> {
    let dur = 1.35;
    let n = frame_count(dur);
    let mut phase = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let sweep = 0.5 - 0.5 * (TAU * 0.75 * t).cos();
            let freq = 260.0 + 340.0 * sweep;
            phase += TAU * freq / SAMPLE_RATE as f32;
            let fundamental = phase.sin() * 0.45;
            let harmonic = (phase * 2.0).sin() * 0.16;
            let env = fade_edge(t, 0.04, dur) * (0.85 + 0.15 * sweep);
            let sample = (fundamental + harmonic) * env * 0.68;
            Frame::from_mono(sample.clamp(-1.0, 1.0))
        })
        .collect()
}

/// The air is sucked in for a third of a second, then rips from top to bottom and keeps groaning.
fn synth_rift_tear_open() -> Vec<Frame> {
    const RIP_AT: f32 = 0.34;
    let dur = 3.6;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0xF303);
    let (mut sub_phase, mut groan_phase) = (0.0_f32, 0.0_f32);
    let (mut lp, mut suck, mut fibre) = (0.0_f32, 0.0_f32, 0.0_f32);
    let mut grain = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let raw = noise.next_signed();
            let env = fade_edge(t, 0.01, dur);
            if t < RIP_AT {
                let k = t / RIP_AT;
                suck += (0.02 + 0.25 * k * k) * (raw - suck);
                return Frame::from_mono(suck * k.powi(3) * env * 0.55);
            }
            let t = t - RIP_AT;
            sub_phase += TAU * (27.0 + 62.0 * (-t * 3.2).exp()) / SAMPLE_RATE as f32;
            let sub = (sub_phase.sin() * 2.2).tanh() * (-t * 1.15).exp() * 0.62;
            // Cloth-like tearing: grains that start dense and slow down.
            if noise.next_signed() > 0.9985 - 0.0065 * (-t * 1.6).exp() {
                grain = 1.0;
            }
            grain *= 0.9965;
            lp += (0.10 + 0.40 * (-t * 1.3).exp()) * (raw - lp);
            fibre += 0.5 * (grain - fibre);
            let rip = (raw - lp) * fibre * (-t * 1.25).exp() * 0.42 + lp * (-t * 5.0).exp() * 0.5;
            groan_phase += TAU * (73.0 - 9.0 * t + 3.0 * (TAU * 0.9 * t).sin()) / SAMPLE_RATE as f32;
            let groan = (groan_phase.sin() + (groan_phase * 1.06).sin() * 0.8)
                * (t * 1.8).min(1.0)
                * (-t * 0.9).exp()
                * 0.16;
            let tail = ((dur - RIP_AT - t) / 0.8).clamp(0.0, 1.0);
            let shared = sub + groan;
            let left = (shared + rip * 1.1) * env * tail * 0.95;
            let right = (shared + rip * 0.8) * env * tail * 0.95;
            Frame::new(left.tanh(), right.tanh())
        })
        .collect()
}

fn synth_cup_rattle() -> Vec<Frame> {
    let dur = 1.5;
    let mut noise = SynthNoise::new(0xF707);
    // The shaking builds up and then settles.
    let hits: Vec<(f32, f32, f32)> = (0..26)
        .map(|i| {
            let at = i as f32 * 0.048 + noise.next_signed() * 0.014 + 0.02;
            let loud = (std::f32::consts::PI * (i as f32 + 1.0) / 27.0).sin();
            (at, 1700.0 + 700.0 * (noise.next_signed() + 1.0), loud * 0.16)
        })
        .collect();
    (0..frame_count(dur))
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let (mut left, mut right) = (0.0_f32, 0.0_f32);
            for (k, (at, hz, loud)) in hits.iter().enumerate() {
                if t >= *at {
                    let hit = beds::clink(t - at, *hz) * loud;
                    left += hit * if k % 2 == 0 { 1.0 } else { 0.5 };
                    right += hit * if k % 2 == 0 { 0.5 } else { 1.0 };
                }
            }
            let table = (TAU * 41.0 * t).sin() * (std::f32::consts::PI * t / dur).sin() * 0.16;
            let env = fade_edge(t, 0.004, dur);
            Frame::new(((left + table) * env).tanh(), ((right + table) * env).tanh())
        })
        .collect()
}

fn synth_fire_roar() -> Vec<Frame> {
    let dur = 2.6;
    let mut noise = SynthNoise::new(0xF808);
    let (mut deep, mut mid, mut pop) = (0.0_f32, 0.0_f32, 0.0_f32);
    (0..frame_count(dur))
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let raw = noise.next_signed();
            deep += 0.012 * (raw - deep);
            mid += 0.09 * (raw - mid);
            if noise.next_signed() > 0.9994 {
                pop = 0.6 + 0.4 * raw.abs();
            }
            pop *= 0.9955;
            let lick = 0.7 + 0.3 * (TAU * 1.7 * t).sin() * (TAU * 0.6 * t).cos();
            // Long soft ends, so repeats every two seconds melt into one blaze.
            let env = (t / 0.6).min(1.0).min((dur - t) / 0.6).max(0.0);
            let body = deep * 3.4 * lick + mid * 0.34 * lick;
            Frame::new(
                ((body + raw * pop * 0.30) * env).tanh() * 0.9,
                ((body + raw * pop * 0.16) * env).tanh() * 0.9,
            )
        })
        .collect()
}

/// A pen drawing a check mark, with two quiet notes under it.
fn synth_tutorial_done() -> Vec<Frame> {
    let dur = 0.62;
    let mut noise = SynthNoise::new(0xF909);
    let mut lp = 0.0_f32;
    (0..frame_count(dur))
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let raw = noise.next_signed();
            lp += 0.30 * (raw - lp);
            let down = (-((t - 0.035) / 0.022).powi(2)).exp();
            let up = (-((t - 0.135) / 0.055).powi(2)).exp();
            let pen = (raw - lp) * (down * 0.13 + up * 0.22);
            let note = |start: f32, hz: f32| {
                let age = t - start;
                if age < 0.0 {
                    return 0.0;
                }
                (TAU * hz * age).sin() * (age * 220.0).min(1.0) * (-age * 9.0).exp()
            };
            let chime = note(0.03, 392.0) * 0.16 + note(0.13, 587.33) * 0.20;
            Frame::from_mono((pen + chime) * fade_edge(t, 0.002, dur))
        })
        .collect()
}

fn synth_bars_whoosh() -> Vec<Frame> {
    let dur = 0.62;
    let mut noise = SynthNoise::new(0xFA0A);
    let (mut a, mut b) = (0.0_f32, 0.0_f32);
    (0..frame_count(dur))
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let swell = (std::f32::consts::PI * t / dur).sin().powi(2);
            let cutoff = 0.015 + 0.07 * swell;
            a += cutoff * (noise.next_signed() - a);
            b += cutoff * (a - b);
            Frame::from_mono((b * 2.4 * swell).tanh() * fade_edge(t, 0.01, dur))
        })
        .collect()
}

fn synth_tailor_stitch() -> Vec<Frame> {
    let dur = 0.34;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0xF404);
    let mut phase = 0.0_f32;
    let mut prev = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let zip_freq = 900.0 + 2100.0 * (1.0 - (-t * 14.0).exp());
            phase += TAU * zip_freq / SAMPLE_RATE as f32;
            let zip = phase.sin() * (-t * 14.0).exp() * 0.38;
            let raw = noise.next_signed();
            let hp = raw - prev;
            prev = raw * 0.65;
            let snap_env = (-(t - 0.12).powi(2) / 0.0005).exp();
            let snap = hp * snap_env * 0.55;
            let env = fade_edge(t, 0.002, dur);
            Frame::from_mono(((zip + snap) * env * 0.75).clamp(-1.0, 1.0))
        })
        .collect()
}

fn synth_heartbeat_contagion() -> Vec<Frame> {
    let dur = 0.68;
    let n = frame_count(dur);
    let mut p1 = 0.0_f32;
    let mut p2 = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let lub_t = (t - 0.04).max(0.0);
            let dub_t = (t - 0.25).max(0.0);
            let lub_env = if t >= 0.04 {
                (lub_t * 60.0).min(1.0) * (-lub_t * 16.0).exp()
            } else {
                0.0
            };
            let dub_env = if t >= 0.25 {
                (dub_t * 60.0).min(1.0) * (-dub_t * 18.0).exp() * 0.78
            } else {
                0.0
            };
            p1 += TAU * (48.0 + 24.0 * lub_env) / SAMPLE_RATE as f32;
            p2 += TAU * (56.0 + 20.0 * dub_env) / SAMPLE_RATE as f32;
            let env = fade_edge(t, 0.004, dur);
            let sample = (p1.sin() * lub_env + p2.sin() * dub_env) * env * 0.72;
            Frame::from_mono(sample.clamp(-1.0, 1.0))
        })
        .collect()
}

fn synth_dialogue_click() -> Vec<Frame> {
    let dur = 0.06;
    let n = frame_count(dur);
    let mut noise = SynthNoise::new(0xF606);
    let mut lp = 0.0_f32;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let env = (-t * 95.0).exp() * fade_edge(t, 0.001, dur);
            let raw = noise.next_signed();
            lp += 0.32 * (raw - lp);
            let tap = (TAU * 360.0 * t).sin() * 0.38;
            Frame::from_mono(((lp * 0.45 + tap) * env * 0.55).clamp(-1.0, 1.0))
        })
        .collect()
}

/// Filtered noise and a few tones, shaped by a function of time: `(noise, dark noise, t)`.
fn sketch(dur: f32, seed: u64, dark: f32, sound: impl Fn(f32, f32, f32) -> f32) -> Vec<Frame> {
    let mut noise = SynthNoise::new(seed);
    let mut lp = 0.0_f32;
    (0..frame_count(dur))
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let raw = noise.next_signed();
            lp += dark * (raw - lp);
            Frame::from_mono((sound(raw, lp, t) * fade_edge(t, 0.002, dur)).tanh())
        })
        .collect()
}

/// 0 at both ends of a stretch of time, 1 in its middle.
fn hump(t: f32, from: f32, to: f32) -> f32 {
    let x = ((t - from) / (to - from)).clamp(0.0, 1.0);
    (std::f32::consts::PI * x).sin().powi(2)
}

fn synth_footstep_tile() -> Vec<Frame> {
    sketch(0.13, 0xA11, 0.3, |raw, lp, t| {
        let heel = (TAU * (88.0 * t + 1.6 * (1.0 - (-t * 40.0).exp()))).sin() * (-t * 42.0).exp() * 0.42;
        let click = (raw - lp) * (-t * 190.0).exp() * 0.34;
        let ring = (TAU * 1150.0 * t).sin() * (-t * 75.0).exp() * 0.10;
        heel + click + ring
    })
}

fn synth_footstep_metal() -> Vec<Frame> {
    sketch(0.42, 0xA12, 0.2, |raw, lp, t| {
        let tone = |hz: f32| (TAU * hz * t).sin();
        let plate = tone(212.0) * 0.22 + tone(347.0) * 0.14 + tone(731.0) * 0.07;
        let thud = tone(74.0) * (-t * 30.0).exp() * 0.4;
        plate * (-t * 12.0).exp() + thud + (raw - lp) * (-t * 120.0).exp() * 0.18
    })
}

fn synth_gear_rattle() -> Vec<Frame> {
    const TICKS: [(f32, f32); 5] =
        [(0.0, 2100.0), (0.035, 3300.0), (0.08, 1700.0), (0.11, 2700.0), (0.16, 2300.0)];
    sketch(0.24, 0xA13, 0.35, |raw, lp, t| {
        let buckles: f32 = TICKS
            .iter()
            .filter(|(at, _)| t >= *at)
            .map(|(at, hz)| (TAU * hz * (t - at)).sin() * (-(t - at) * 90.0).exp() * 0.10)
            .sum();
        // Canvas rubbing on canvas.
        let cloth = (raw - lp) * 0.10 * hump(t, 0.0, 0.24);
        buckles + cloth + lp * 0.35 * (-t * 22.0).exp()
    })
}

fn synth_breath() -> Vec<Frame> {
    sketch(0.62, 0xA14, 0.16, |raw, lp, t| {
        // Out through the mouth, then a sharper breath in.
        lp * hump(t, 0.0, 0.30) * 0.75 + (raw * 0.12 + lp * 0.25) * hump(t, 0.34, 0.60)
    })
}

fn synth_door_open() -> Vec<Frame> {
    sketch(1.0, 0xA15, 0.1, |raw, lp, t| {
        let latch = |at: f32| {
            let click = raw * 0.3 + (TAU * 940.0 * t).sin() * 0.2;
            if t < at { 0.0 } else { click * (-(t - at) * 90.0).exp() }
        };
        // The hinge sticks and slips, more slowly as the door comes to rest.
        let turn = (t - 0.14).max(0.0);
        let phase = TAU * (330.0 - 60.0 * turn) * turn;
        let slip = ((TAU * 23.0 * turn * (1.0 - 0.3 * turn)).sin() * 3.0).tanh() * 0.5 + 0.5;
        let swing = hump(turn, 0.0, 0.8);
        let creak = (phase.sin() * 0.5 + (phase * 2.7).sin() * 0.25) * slip * swing * 0.22;
        latch(0.0) + latch(0.09) + creak + lp * swing * 0.4
    })
}

fn synth_door_slam() -> Vec<Frame> {
    sketch(0.9, 0xA16, 0.12, |raw, lp, t| {
        let boom = (TAU * (52.0 * t + 1.4 * (1.0 - (-t * 26.0).exp()))).sin() * (-t * 7.5).exp() * 0.85;
        let wood = lp * (-t * 13.0).exp() * 1.4 + raw * (-t * 95.0).exp() * 0.4;
        let rattle = if t > 0.12 {
            (lp * 0.9 + (TAU * 640.0 * t).sin() * 0.12) * (-(t - 0.12) * 45.0).exp()
        } else {
            0.0
        };
        boom + wood + rattle
    })
}

fn synth_paper_turn() -> Vec<Frame> {
    sketch(0.38, 0xA17, 0.45, |raw, lp, t| {
        let fold = ((TAU * 31.0 * t).sin() * (TAU * 17.0 * t).cos() * 3.0).tanh();
        (raw - lp) * hump(t, 0.0, 0.38) * (0.55 + 0.45 * fold) * 0.5
    })
}

fn synth_drip() -> Vec<Frame> {
    sketch(0.5, 0xA18, 0.2, |_, _, t| {
        let drop = |age: f32, hz: f32| {
            if age < 0.0 {
                return 0.0;
            }
            // The bubble closes, so the pitch rises.
            (TAU * hz * (age + age * age * 7.0)).sin() * (-age * 38.0).exp()
        };
        drop(t, 780.0) * 0.42 + drop(t - 0.11, 1180.0) * 0.14
    })
}

fn synth_far_thud() -> Vec<Frame> {
    sketch(1.9, 0xA19, 0.012, |_, lp, t| {
        let body = (TAU * (31.0 * t + 0.7 * (1.0 - (-t * 14.0).exp()))).sin() * (-t * 2.7).exp() * 0.6;
        body + lp * 2.6 * (t * 9.0).min(1.0) * (-t * 2.0).exp()
    })
}

/// A voice far down the street. High and torn, but dull with distance.
fn synth_far_scream() -> Vec<Frame> {
    let mut frames = sketch(1.5, 0xA20, 0.3, |raw, lp, t| {
        // The integral of a pitch that jumps up and then sinks.
        let sink = (t - 0.4).max(0.0);
        let phase = TAU * (620.0 * t + 390.0 * t.min(0.4) * t - 105.0 * sink * sink)
            + 1.6 * (TAU * 6.5 * t).sin();
        let voice = phase.sin() + (phase * 2.0).sin() * 0.7 + (phase * 3.0).sin() * 0.35;
        let env = (t * 14.0).min(1.0) * ((1.5 - t) / 0.7).clamp(0.0, 1.0);
        (voice * 0.34 + (raw - lp) * 0.10) * env
    });
    let (mut a, mut b) = (0.0_f32, 0.0_f32);
    for frame in &mut frames {
        a += 0.12 * (frame.left - a);
        b += 0.12 * (a - b);
        *frame = Frame::from_mono((b * 2.2).tanh());
    }
    frames
}

/// Builds the overlay loops side by side.
fn synthesize_all_layers() -> Vec<(Layer, StaticSoundData)> {
    let build = |layer| StaticSoundData {
        sample_rate: MUSIC_SAMPLE_RATE,
        frames: beds::synthesize_layer(layer).into(),
        settings: StaticSoundSettings::new(),
        slice: None,
    };
    std::thread::scope(|scope| {
        let jobs = beds::ALL_LAYERS.map(|layer| (layer, scope.spawn(move || build(layer))));
        jobs.into_iter()
            .filter_map(|(layer, job)| job.join().ok().map(|data| (layer, data)))
            .collect()
    })
}

/// Builds all music loops side by side, so the game does not start noticeably later.
fn synthesize_all_music() -> BTreeMap<MusicState, StaticSoundData> {
    std::thread::scope(|scope| {
        let jobs = ALL_MUSIC_STATES.map(|state| (state, scope.spawn(move || synthesize_music(state))));
        jobs.into_iter()
            .filter_map(|(state, job)| job.join().ok().map(|data| (state, data)))
            .collect()
    })
}

/// Rounds a frequency so that it completes whole cycles in one music loop.
fn loop_hz(hz: f32) -> f32 {
    (hz * MUSIC_LOOP_SECS).round() / MUSIC_LOOP_SECS
}

/// Seconds since an event at `start`, wrapping around the loop so tails cross the seam.
fn since(t: f32, start: f32) -> f32 {
    (t - start).rem_euclid(MUSIC_LOOP_SECS)
}

/// Distant music-box note with a slightly sour second string.
fn box_note(age: f32, hz: f32) -> f32 {
    let env = (age * 60.0).min(1.0) * (-age * 1.7).exp();
    if env < 1.0e-4 {
        return 0.0;
    }
    ((TAU * hz * age).sin() + (TAU * hz * 1.006 * age).sin() * 0.6 + (TAU * hz * 3.01 * age).sin() * 0.12)
        * env
}

/// Low drum: a falling sine that dies quickly.
fn drum(age: f32, hz: f32, decay: f32) -> f32 {
    let env = (age * 400.0).min(1.0) * (-age * decay).exp();
    if env < 1.0e-4 {
        return 0.0;
    }
    // The integral of a pitch that drops from 2.2 * hz to hz.
    let phase = hz * age + hz * 1.2 / 24.0 * (1.0 - (-24.0 * age).exp());
    (TAU * phase).sin() * env
}

/// Wind whose end is blended into its beginning, so the loop has no click.
fn looped_wind(seed: u64, cutoff: f32, frames: usize) -> Vec<f32> {
    let blend = (MUSIC_SAMPLE_RATE as usize).min(frames / 2);
    let mut noise = SynthNoise::new(seed);
    let (mut a, mut b) = (0.0_f32, 0.0_f32);
    let raw: Vec<f32> = (0..frames + blend)
        .map(|_| {
            a += cutoff * (noise.next_signed() - a);
            b += cutoff * (a - b);
            b
        })
        .collect();
    (0..frames)
        .map(|i| {
            if i < blend {
                let k = i as f32 / blend as f32;
                raw[i] * k.sqrt() + raw[frames + i] * (1.0 - k).sqrt()
            } else {
                raw[i]
            }
        })
        .collect()
}

/// One 16-second loop per music state. The same four-note lullaby the radio plays returns in
/// the calm and death loops; suspicion and chase are built on the interval that spoils it.
fn synthesize_music(state: MusicState) -> StaticSoundData {
    if beds::is_place(state) {
        return StaticSoundData {
            sample_rate: MUSIC_SAMPLE_RATE,
            frames: beds::synthesize_bed(state).into(),
            settings: StaticSoundSettings::new(),
            slice: None,
        };
    }
    const LULLABY: [(f32, f32); 4] = [(1.0, 440.0), (3.5, 523.25), (5.5, 493.88), (8.0, 392.0)];
    // (drone pitches, overall level, wind level, wind brightness)
    let (drone, level, wind_level, wind_cut): ([f32; 3], f32, f32, f32) = match state {
        MusicState::Calm => ([55.0, 82.4, 110.0], 0.30, 1.5, 0.030),
        MusicState::Suspicion => ([51.9, 55.0, 77.8], 0.34, 1.0, 0.045),
        MusicState::Chase => ([55.0, 58.3, 82.4], 0.36, 0.8, 0.090),
        MusicState::Relief => ([65.4, 98.0, 130.8], 0.28, 0.9, 0.025),
        MusicState::Death => ([41.2, 43.7, 61.7], 0.36, 1.2, 0.020),
        MusicState::Cafe | MusicState::Street | MusicState::Hush | MusicState::Panic => {
            unreachable!("places are built in beds.rs")
        }
    };
    let drone = drone.map(loop_hz);
    let n = (MUSIC_LOOP_SECS * MUSIC_SAMPLE_RATE as f32) as usize;
    let wind = looped_wind(0x3001 + state as u64, wind_cut, n);

    let frames: Vec<Frame> = (0..n)
        .map(|i| {
            let t = i as f32 / MUSIC_SAMPLE_RATE as f32;
            let slow = |cycles: f32, phase: f32| {
                0.5 + 0.5 * (TAU * (cycles * t / MUSIC_LOOP_SECS + phase)).sin()
            };
            let bed = |hz: f32| (TAU * hz * t).sin() + (TAU * hz * 2.0 * t).sin() * 0.35;
            let root = bed(drone[0]) * (0.30 + 0.14 * slow(1.0, 0.0));
            let second = bed(drone[1]) * (0.10 + 0.20 * slow(2.0, 0.3));
            let third = bed(drone[2]) * (0.06 + 0.16 * slow(3.0, 0.7));
            let gust = wind[i] * wind_level * (0.35 + 0.65 * slow(2.0, 0.55));

            let mut lead = 0.0_f32;
            let mut hits = 0.0_f32;
            match state {
                MusicState::Calm => {
                    for (start, hz) in LULLABY {
                        lead += box_note(since(t, start), hz) * 0.055;
                    }
                }
                MusicState::Suspicion => {
                    // A thin bowed semitone that swells and withdraws, over a slow double knock.
                    let bow = (TAU * loop_hz(622.3) * t).sin() + (TAU * loop_hz(659.3) * t).sin();
                    lead += bow * 0.035 * slow(2.0, 0.75).powi(3);
                    let beat = t.rem_euclid(2.0);
                    hits += drum(beat, 46.0, 11.0) * 0.55;
                    if beat >= 0.32 {
                        hits += drum(beat - 0.32, 42.0, 13.0) * 0.35;
                    }
                }
                MusicState::Chase => {
                    // 150 beats a minute, with every fourth beat doubled.
                    let beat = t.rem_euclid(0.4);
                    let index = (t / 0.4) as u32 % 4;
                    hits += drum(beat, 52.0, 12.0) * if index == 0 { 0.85 } else { 0.55 };
                    if index == 3 && beat >= 0.2 {
                        hits += drum(beat - 0.2, 70.0, 18.0) * 0.5;
                    }
                    let saw = |hz: f32| 2.0 * (hz * t).fract() - 1.0;
                    let grind = saw(loop_hz(110.0)) + saw(loop_hz(116.5));
                    lead += grind * 0.055 * (-beat * 6.0).exp();
                    let shriek = (TAU * loop_hz(932.3) * t).sin() + (TAU * loop_hz(987.8) * t).sin();
                    lead += shriek * 0.022 * slow(4.0, 0.0).powi(4);
                }
                MusicState::Relief => {
                    lead += box_note(since(t, 2.0), 392.0) * 0.05;
                    lead += box_note(since(t, 5.0), 523.25) * 0.05;
                    lead += box_note(since(t, 9.0), 659.25) * 0.04;
                }
                MusicState::Death => {
                    for (start, hz) in LULLABY {
                        lead += box_note(since(t, start * 1.5), hz * 0.5) * 0.09;
                    }
                }
                _ => {}
            }

            // A gentle limiter keeps stacked layers from ever clipping.
            let left = (root + second * 0.8 + third * 1.1 + gust + lead * 1.1 + hits) * level;
            let right = (root + second * 1.1 + third * 0.8 + gust * 0.8 + lead * 0.9 + hits) * level;
            Frame::new((left * 1.6).tanh() * 0.6, (right * 1.6).tanh() * 0.6)
        })
        .collect();
    StaticSoundData {
        sample_rate: MUSIC_SAMPLE_RATE,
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
        for frame in beds::ALL_LAYERS.into_iter().flat_map(beds::synthesize_layer) {
            assert!(frame.left.abs() <= 1.0 && frame.right.abs() <= 1.0, "too loud or not a number");
        }
        for state in ALL_MUSIC_STATES {
            let data = synthesize_music(state);
            assert!(!data.frames.is_empty());
            for frame in data.frames.iter() {
                assert!(frame.left.is_finite() && frame.right.is_finite());
                assert!(frame.left.abs() <= 1.0 && frame.right.abs() <= 1.0);
            }
        }
    }

    #[test]
    fn music_loops_have_no_click_at_the_seam() {
        let music = synthesize_all_music().into_iter().map(|(s, d)| (format!("{s:?}"), d));
        let layers = synthesize_all_layers().into_iter().map(|(l, d)| (format!("{l:?}"), d));
        for (state, data) in music.chain(layers) {
            let frames = &data.frames;
            let biggest_step = frames
                .windows(2)
                .map(|w| (w[1].left - w[0].left).abs())
                .fold(0.0_f32, f32::max);
            let seam = (frames[0].left - frames[frames.len() - 1].left).abs();
            assert!(seam <= biggest_step * 1.5 + 1e-3, "{state:?}: seam {seam}, step {biggest_step}");
        }
    }

    fn rms(frames: &[Frame]) -> f32 {
        (frames.iter().map(|f| f.left * f.left).sum::<f32>() / frames.len() as f32).sqrt()
    }

    #[test]
    fn places_have_sensible_levels() {
        let level = |state| rms(&synthesize_music(state).frames);
        let (cafe, street) = (level(MusicState::Cafe), level(MusicState::Street));
        let (hush, panic) = (level(MusicState::Hush), level(MusicState::Panic));
        let calm = level(MusicState::Calm);
        println!("calm {calm:.3} cafe {cafe:.3} street {street:.3} hush {hush:.3} panic {panic:.3}");
        assert!(hush < cafe * 0.6 && hush < street * 0.8, "the hush must be quieter than the day");
        assert!(panic > cafe * 1.3, "panic must be louder than the café");
    }

    #[test]
    #[ignore = "writes every sound to UC_WAV_DIR, for listening"]
    fn write_wavs() {
        let Some(dir) = std::env::var_os("UC_WAV_DIR").map(std::path::PathBuf::from) else {
            return;
        };
        std::fs::create_dir_all(&dir).unwrap();
        let save = |name: String, data: &StaticSoundData| {
            let samples: Vec<u8> = data
                .frames
                .iter()
                .flat_map(|f| [f.left, f.right])
                .flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
                .collect();
            let (rate, len) = (data.sample_rate, samples.len() as u32);
            let mut wav = Vec::with_capacity(samples.len() + 44);
            wav.extend(b"RIFF");
            wav.extend((36 + len).to_le_bytes());
            wav.extend(b"WAVEfmt ");
            wav.extend(16u32.to_le_bytes());
            wav.extend([1, 0, 2, 0]);
            wav.extend(rate.to_le_bytes());
            wav.extend((rate * 4).to_le_bytes());
            wav.extend([4, 0, 16, 0]);
            wav.extend(b"data");
            wav.extend(len.to_le_bytes());
            wav.extend(samples);
            std::fs::write(dir.join(format!("{name}.wav")), wav).unwrap();
        };
        let start = std::time::Instant::now();
        let music = synthesize_all_music();
        println!("all loops in {:?}", start.elapsed());
        for (state, data) in &music {
            save(format!("bed_{state:?}"), data);
        }
        for (layer, data) in &synthesize_all_layers() {
            println!("{layer:?} {:.3}", rms(&data.frames));
            save(format!("layer_{layer:?}"), data);
        }
        for cue in ALL_AUDIO_CUES {
            save(format!("cue_{cue:?}"), &synthesize_cue(cue));
        }
    }

    #[test]
    fn slow_time_lowers_pitch_and_level_but_never_silences() {
        let mut engine = KiraAudioEngine::new(None);
        assert_eq!((engine.slow_pitch(), engine.slow_level()), (1.0, 1.0));
        engine.set_time_scale(0.3);
        assert!(engine.slow_pitch() < 0.85 && engine.slow_pitch() > 0.6);
        assert!(engine.slow_level() < 0.9 && engine.slow_level() > 0.6);
        engine.set_time_scale(f32::NAN);
        assert_eq!(engine.slow_pitch(), 1.0);
    }

    #[test]
    fn threat_quiets_hiding_and_drives_a_chase() {
        let (hide_far, heart_far) = threat(Some(MusicSlot::Hide), 30.0);
        let (hide_near, heart_near) = threat(Some(MusicSlot::Hide), 2.0);
        assert!(hide_near < hide_far * 0.5 && heart_near > 0.9 && heart_far == 0.0);
        assert!(threat(Some(MusicSlot::Chase), 4.0).0 > threat(Some(MusicSlot::Chase), 30.0).0);
        assert_eq!(threat(Some(MusicSlot::Cafe), 1.0), (1.0, 0.0));
        assert_eq!(threat(None, f32::INFINITY), (1.0, 0.0));
    }

    #[test]
    fn long_stays_leave_quiet_gaps_only_in_calm_parts() {
        let quiet_secs = |slot| (0..180).filter(|s| pace(slot, *s as f32) < 0.01).count();
        assert!((20..45).contains(&quiet_secs(MusicSlot::Hide)));
        assert_eq!(pace(MusicSlot::Cafe, 0.0), 1.0);
        assert_eq!(quiet_secs(MusicSlot::Chase), 0);
    }

    #[test]
    fn hush_silences_music_at_once_and_slots_have_stand_ins() {
        let mut engine = KiraAudioEngine::new(None);
        // Silent: tests must not be heard.
        engine.set_music_volume(0.0);
        engine.set_place_volume(0.0);
        engine.set_music_state(MusicState::Chase, 20.0);
        for _ in 0..120 {
            engine.update(1.0 / 60.0);
        }
        assert_eq!(engine.weights[&MusicState::Chase], 1.0);
        engine.set_music_state(MusicState::Hush, 20.0);
        engine.update(1.0 / 60.0);
        assert_eq!(engine.weights[&MusicState::Chase], 0.0);
        for slot in MusicSlot::ALL {
            let (state, layer) = stand_in(slot);
            assert!(state.is_some() != layer.is_some(), "{slot:?}");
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
