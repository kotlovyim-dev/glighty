//! Interactive desktop window. One app plays every level: Stage 1 and the Stage 2 prologue.

mod pacing;
mod senses;
mod window;

use std::sync::Arc;
use std::time::{Duration, Instant};

use uc_audio::{AudioSink, KiraAudioEngine};
use uc_anim::GameFeelState;
use uc_core::{
    AccessibilityConfig, Activity, AlertState, AudioCue, FIXED_DT, GameOutcome, HeroBackground, Locale,
    MusicSlot, MusicState, PrologueBeat, RunSeed, Vec3,
};
use uc_ecs::InputFrame;
use uc_narrative::DialogueBundle;
use uc_sim::prologue::CinematicShot;
use uc_sim::{PrologueSession, Stage1Session};
use uc_ui::{HudMotion, UserSettings};
use uc_world::WorldSpec;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId, WindowLevel};

pub use self::pacing::FrameReport;
use self::pacing::{FrameClock, FrameSample, FrameStats, LowLag, Pacer, limit_below, wait_until};
use self::senses::{Scene, Senses, Spot, footstep, walled};
use self::window::GpuWindow;

use crate::animate::ActorAnimator;
use crate::camera::{
    CameraLayers, CameraSubject, CameraView, FollowCamera, Motion, ShotCamera, WorldInterpolator,
};
use crate::overlay::{LiveInfo, Notice, OverlayFrame};
use crate::pipeline::RenderPassInput;
use crate::screens::{Click, MenuHit, MenuItem, MenuSettings, OverlayScreen};
use crate::warp::{self, FrameCap, LateLook, LookMark, Pose, WarpAim};
use crate::{PostEffectsState, QualityPreset, RenderError, RenderFlags, SceneMood};

const LOOK_RADIANS_PER_COUNT: f32 = 0.0028;
/// Same limits the simulation applies to the player's pitch.
const PITCH_LIMITS: (f32, f32) = (-1.1, 0.9);
/// Part of the full camera shake that is shown, normally and with reduced flashing.
const SHAKE_STRENGTH: (f32, f32) = (0.6, 0.15);
const NOTICE_SECS: f32 = 2.2;
/// Slowest and fastest mouse the menu offers, in tenths of the normal speed.
const MOUSE_SPEEDS: (i32, i32) = (2, 20);
/// Recorded music of the prologue, seen from the folder the game is started in.
const TRACKS_DIR: &str = "games/unquenched/assets/raw/music/prologue";
/// A click this soon after replies appear was meant as a blow, not as an answer.
const REPLY_GUARD_SECS: f32 = 0.35;

/// Opens the Stage 1 proving ground in a desktop window.
///
/// WASD move, mouse look, Shift sprint, Ctrl crouch, hold Q observe, E interact, F bell,
/// L lantern, left mouse or Space strike, R restart, Esc pause, F11 fullscreen, F4 language,
/// Holding Space skips a cinematic moment. Settings are kept between runs.
/// F1 outlines, F2 fog, F3 cel, F5 SSAO, F6 volumetric fog, F7 reduced flash, F8 frame times,
/// F9 Frame Warp.
///
/// `fps_limit` draws the scene at most this often, to try Frame Warp at low frame rates.
pub fn run_interactive(
    spec: WorldSpec,
    seed: u64,
    fps_limit: Option<u32>,
) -> Result<(), RenderError> {
    run(Level::ProvingGround(Box::new(Stage1Session::new(spec, RunSeed(seed)))), fps_limit)
}

/// Opens the Stage 2 Edgewall prologue. Same controls, plus 1-4 or a click to answer in dialogue.
/// R restarts at once after the end of a run; before that it opens the pause menu to confirm.
pub fn run_interactive_prologue(
    spec: WorldSpec,
    dialogue: DialogueBundle,
    background: HeroBackground,
    seed: u64,
    fps_limit: Option<u32>,
) -> Result<(), RenderError> {
    let session = PrologueSession::new(spec, dialogue, background, RunSeed(seed));
    run(Level::Prologue(Box::new(session)), fps_limit)
}

fn run(level: Level, fps_limit: Option<u32>) -> Result<(), RenderError> {
    let mut app = GameApp::new(level);
    app.cap = fps_limit.map(FrameCap::new);
    drive(app).map(|_| ())
}

/// One setting to measure: low input lag (0 off, 1 on, 2 boost) and V-Sync. `plain_vsync` stands
/// for a card that offers nothing better than waiting for the monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LagTest {
    pub low_lag: u8,
    pub vsync: bool,
    pub plain_vsync: bool,
    pub frame_warp: bool,
}

/// Plays the prologue by itself in a silent window of `size` pixels behind all others, which never
/// takes the mouse or the keyboard, for `secs` per setting, and returns what the frames took. Nothing is saved.
pub fn measure_input_lag(
    spec: WorldSpec,
    dialogue: DialogueBundle,
    tests: &[LagTest],
    size: [u32; 2],
    secs: f32,
) -> Result<Vec<(LagTest, FrameReport)>, RenderError> {
    let session = PrologueSession::new(spec, dialogue, HeroBackground::default(), RunSeed(42));
    let mut app = GameApp::new(Level::Prologue(Box::new(session)));
    app.settings_path = None;
    app.effects_volume = 0;
    app.music_volume = 0;
    app.apply_volumes();
    app.focused = false;
    app.mode = Mode::Playing;
    app.trial = Some(Trial { tests: tests.to_vec(), size, secs, left: 0.0, next: 0, done: Vec::new() });
    drive(app).map(|app| app.trial.map_or_else(Vec::new, |trial| trial.done))
}

struct Trial {
    tests: Vec<LagTest>,
    size: [u32; 2],
    secs: f32,
    left: f32,
    next: usize,
    done: Vec<(LagTest, FrameReport)>,
}

/// Runs the window until it is closed.
fn drive(mut app: GameApp) -> Result<GameApp, RenderError> {
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    event_loop.run_app(&mut app)?;
    match app.fatal_error.take() {
        Some(err) => Err(err),
        None => Ok(app),
    }
}

/// The simulation being played. Everything else in this file is the same for every level.
enum Level {
    ProvingGround(Box<Stage1Session>),
    Prologue(Box<PrologueSession>),
}

impl Level {
    fn base(&self) -> &Stage1Session {
        match self {
            Level::ProvingGround(session) => session,
            Level::Prologue(session) => &session.base,
        }
    }

    fn base_mut(&mut self) -> &mut Stage1Session {
        match self {
            Level::ProvingGround(session) => session,
            Level::Prologue(session) => &mut session.base,
        }
    }

    fn step(&mut self, input: InputFrame, audio: &mut impl AudioSink) {
        match self {
            Level::ProvingGround(session) => session.step_tick(input, audio),
            Level::Prologue(session) => session.step_tick(input, audio),
        }
    }

    fn title_key(&self) -> &'static str {
        match self {
            Level::ProvingGround(_) => "ui.level.proving_ground",
            Level::Prologue(_) => "ui.level.prologue",
        }
    }

    fn is_prologue(&self) -> bool {
        matches!(self, Level::Prologue(_))
    }

    fn shot(&self) -> Option<CinematicShot> {
        match self {
            Level::ProvingGround(_) => None,
            Level::Prologue(session) => session.cinematic_shot(),
        }
    }

    /// Where the player is on an ordinary day, as a sound. `None` once the day is over.
    fn everyday_place(&self) -> Option<MusicState> {
        let base = self.base();
        if base.hud.daylight <= 0.5 {
            return None;
        }
        let at = base.player_pos() + Vec3::Y;
        let indoors = is_seated(base.world.players[&base.player_id()].activity)
            || base
                .spec
                .zones
                .iter()
                .any(|zone| zone.id.0.contains("cafe") && zone.contains_point(at));
        Some(if indoors { MusicState::Cafe } else { MusicState::Street })
    }

    fn set_reduced_flash(&mut self, on: bool) {
        if let Level::Prologue(session) = self {
            session.accessibility.reduced_flash = on;
        }
    }
}

fn is_seated(activity: Activity) -> bool {
    matches!(activity, Activity::Sit | Activity::SitDrink | Activity::SitTalk)
}

/// Passes one tick's sound on. Effects follow the player's volume setting, and of several wishes
/// for music in the same tick the last one counts, so a level can overrule the common rules.
struct VolumeSink<'a> {
    inner: &'a mut KiraAudioEngine,
    effects: f32,
    music: Option<(MusicState, f32)>,
    elapsed: f32,
    /// Sounds of this tick: cue, place, loudness, variation.
    cues: Vec<(AudioCue, Vec3, f32, f32)>,
}

impl<'a> VolumeSink<'a> {
    fn new(inner: &'a mut KiraAudioEngine, effects_volume: u8) -> Self {
        Self { inner, effects: f32::from(effects_volume) / 10.0, music: None, elapsed: 0.0, cues: Vec::new() }
    }

    /// Call after the tick. On an ordinary day the place is heard instead of the calm music.
    /// Returns what the music follows now.
    fn finish(mut self, level: &Level) -> Option<(MusicState, f32)> {
        self.play_cues(level);
        let place = level.everyday_place();
        let hud = &level.base().hud;
        self.inner.set_place(place);
        self.inner.set_music_slot(
            hud.music_slot.or((place == Some(MusicState::Cafe)).then_some(MusicSlot::Cafe)),
        );
        let lesson = hud.tutorial.is_some() && hud.time_scale < 0.9;
        self.inner.set_music_duck(hud.dialogue_active || hud.subtitle_key.is_some() || lesson);
        if let Some((state, distance)) = self.music {
            let state = match place {
                Some(place) if state == MusicState::Calm => place,
                _ => state,
            };
            self.inner.set_music_state(state, distance);
        }
        self.inner.update(self.elapsed);
        self.music
    }

    /// Steps sound like the floor they fall on, and walls dull what is behind them.
    fn play_cues(&mut self, level: &Level) {
        let base = level.base();
        let feet = base.player_pos();
        let ear = feet + Vec3::Y * 1.5;
        let sprinting = base.world.players[&base.player_id()].sprinting;
        for (cue, pos, volume, jitter) in std::mem::take(&mut self.cues) {
            let volume = volume * self.effects;
            let own_step = matches!(cue, AudioCue::FootstepStone | AudioCue::FootstepWood)
                && pos.distance(feet) < 0.8;
            if !own_step {
                let dull = walled(&base.physics, ear, pos);
                self.inner.play_at(cue, pos, volume, 1.0, jitter, dull);
                continue;
            }
            let (loud, pitch) = if sprinting { (1.35, 0.9) } else { (1.0, 1.0) };
            let cue = footstep(&base.spec, feet);
            self.inner.play_at(cue, pos, volume * loud, pitch, jitter, false);
            if sprinting {
                // Cloth, straps and whatever is in the backpack.
                self.inner.play_at(AudioCue::GearRattle, ear, 0.3 * self.effects, 1.0, 0.1, false);
            }
        }
    }
}

impl AudioSink for VolumeSink<'_> {
    fn play_3d(&mut self, cue: AudioCue, pos: Vec3, volume: f32, pitch_jitter: f32) {
        self.cues.push((cue, pos, volume, pitch_jitter));
    }

    fn set_listener(&mut self, pos: Vec3, forward: Vec3, right: Vec3) {
        self.inner.set_listener(pos, forward, right);
    }

    fn set_music_state(&mut self, state: MusicState, nearest_monster_dist: f32) {
        self.music = Some((state, nearest_monster_dist));
    }

    fn update(&mut self, dt: f32) {
        self.elapsed += dt;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Start,
    Playing,
    Paused { selected: usize },
}

const QUALITY_NAMES: [(&str, QualityPreset); 3] = [
    ("low", QualityPreset::Low),
    ("medium", QualityPreset::Medium),
    ("high", QualityPreset::High),
];

/// Keys that act for as long as they are down.
#[derive(Clone, Copy, Debug, Default)]
struct HeldKeys {
    forward: bool,
    back: bool,
    left: bool,
    right: bool,
    sprint: bool,
    crouch: bool,
    observe: bool,
    /// Space, pressed after a cinematic moment began.
    skip: bool,
}

/// Presses waiting for the next simulation tick.
#[derive(Clone, Copy, Debug, Default)]
struct PendingInput {
    toggle_lantern: bool,
    throw_bell: bool,
    interact: bool,
    strike: bool,
    choice: Option<u8>,
}

/// The picture Frame Warp can slide: how it was drawn, and when.
#[derive(Clone, Copy, Debug)]
struct Drawn {
    view: CameraView,
    feet: Vec3,
    alpha: f32,
    at: f64,
}

struct GameApp {
    level: Level,
    audio: KiraAudioEngine,
    gpu: Option<GpuWindow>,
    fatal_error: Option<RenderError>,

    mode: Mode,
    focused: bool,
    minimized: bool,
    mouse_captured: bool,
    cursor: [f32; 2],
    menu_hits: Vec<MenuHit>,
    quit: bool,
    trial: Option<Trial>,
    /// How long there have been replies to choose from.
    choosing_secs: f32,

    flags: RenderFlags,
    reduced_flash: bool,
    effects_volume: u8,
    music_volume: u8,
    mouse_speed: u8,
    camera_motion: u8,
    low_lag: u8,
    vsync: bool,
    frame_limit: bool,
    /// Where settings are kept, and what the file holds right now.
    settings_path: Option<std::path::PathBuf>,
    saved: UserSettings,
    /// The prologue has a checkpoint before the alley, so losing resumes there.
    reached_alley: bool,
    notice: Option<(&'static str, bool, f32)>,

    held: HeldKeys,
    pending: PendingInput,
    look: LateLook,
    /// How much of the mouse motion the simulation has had.
    look_used: LookMark,
    /// Hit-stop and shake for Stage 1. The prologue session brings its own.
    feel: GameFeelState,
    /// A blow is holding the picture still for a moment.
    hit_stop: bool,
    /// Mouse motion the frozen prologue has taken but not applied yet.
    look_in_flight: [f32; 2],

    /// Every time below is in seconds since this moment.
    epoch: Instant,
    last_frame: f64,
    clock: FrameClock,
    cap: Option<FrameCap>,
    drawn: Option<Drawn>,
    /// How fast the hero moved between the last two drawn frames.
    drift: Vec3,
    pacer: Pacer,
    stats: FrameStats,
    refresh_known: f64,
    show_report: bool,
    report: FrameReport,
    report_at: f64,
    accumulator: f32,
    ui_time: f32,
    deaths: u32,
    interpolator: WorldInterpolator,
    camera: FollowCamera,
    shots: ShotCamera,
    layers: CameraLayers,
    /// Last event of the simulation the camera has reacted to.
    event_seen: u32,
    nearest: f32,
    music: MusicState,
    senses: Senses,
    /// Speed of time in the picture and the sound, eased.
    time_scale: f32,
    /// Clock of everything that only moves in the picture, such as sparks and fog.
    picture_time: f32,
    shake: [Vec3; 2],
    animator: ActorAnimator,
    motion: HudMotion,
}

impl GameApp {
    fn new(level: Level) -> Self {
        let mut interpolator = WorldInterpolator::default();
        interpolator.reset(&level.base().world);
        let mut audio = KiraAudioEngine::new(None);
        audio.load_tracks(std::path::Path::new(TRACKS_DIR));
        let mut app = Self {
            level,
            audio,
            gpu: None,
            fatal_error: None,
            mode: Mode::Start,
            focused: true,
            minimized: false,
            mouse_captured: false,
            cursor: [0.0; 2],
            menu_hits: Vec::new(),
            quit: false,
            trial: None,
            choosing_secs: 0.0,
            flags: RenderFlags::default(),
            reduced_flash: false,
            effects_volume: 10,
            music_volume: 10,
            mouse_speed: 10,
            camera_motion: 100,
            low_lag: 1,
            vsync: true,
            frame_limit: false,
            settings_path: UserSettings::default_path(),
            saved: UserSettings::default(),
            reached_alley: false,
            notice: None,
            held: HeldKeys::default(),
            pending: PendingInput::default(),
            look: LateLook::default(),
            look_used: LookMark::default(),
            feel: GameFeelState::default(),
            hit_stop: false,
            look_in_flight: [0.0; 2],
            epoch: Instant::now(),
            last_frame: 0.0,
            clock: FrameClock::default(),
            cap: None,
            drawn: None,
            drift: Vec3::ZERO,
            pacer: Pacer::default(),
            stats: FrameStats::default(),
            refresh_known: f64::NEG_INFINITY,
            show_report: false,
            report: FrameReport::default(),
            report_at: 0.0,
            accumulator: 0.0,
            ui_time: 0.0,
            deaths: 0,
            interpolator,
            camera: FollowCamera::default(),
            shots: ShotCamera::default(),
            layers: CameraLayers::default(),
            event_seen: 0,
            nearest: f32::INFINITY,
            music: MusicState::Calm,
            senses: Senses::default(),
            time_scale: 1.0,
            picture_time: 0.0,
            shake: [Vec3::ZERO; 2],
            animator: ActorAnimator::default(),
            motion: HudMotion::default(),
        };
        app.load_settings();
        app
    }

    // --- Modes and settings -----------------------------------------------------------------

    fn load_settings(&mut self) {
        let loaded = self.settings_path.as_deref().and_then(UserSettings::load);
        let Some(settings) = loaded else {
            return;
        };
        self.level.base_mut().hud.locale = settings.locale;
        self.effects_volume = settings.effects_volume;
        self.music_volume = settings.music_volume;
        self.mouse_speed = settings.mouse_speed;
        self.camera_motion = settings.camera_motion;
        self.low_lag = settings.low_lag;
        self.vsync = settings.vsync;
        self.frame_limit = settings.frame_limit;
        self.set_reduced_flash(settings.reduced_flash);
        let preset = QUALITY_NAMES.iter().find(|(name, _)| *name == settings.quality);
        if let Some((_, preset)) = preset {
            self.flags = RenderFlags { hud: self.flags.hud, ..preset.to_flags() };
        }
        self.flags.frame_warp = settings.frame_warp;
        self.apply_volumes();
        self.saved = settings;
    }

    /// Writes the settings if they changed. A failure only costs the change, so it stays quiet.
    fn save_settings(&mut self) {
        let quality = self
            .quality()
            .and_then(|q| QUALITY_NAMES.iter().find(|(_, preset)| *preset == q));
        let settings = UserSettings {
            locale: self.level.base().hud.locale,
            effects_volume: self.effects_volume,
            music_volume: self.music_volume,
            mouse_speed: self.mouse_speed,
            reduced_flash: self.reduced_flash,
            camera_motion: self.camera_motion,
            low_lag: self.low_lag,
            vsync: self.vsync,
            frame_limit: self.frame_limit,
            frame_warp: self.flags.frame_warp,
            // Single passes switched by hand are for testing and are not kept.
            quality: quality.map_or_else(|| self.saved.quality.clone(), |(name, _)| (*name).into()),
        };
        if settings != self.saved {
            if let Some(path) = &self.settings_path {
                let _ = settings.save(path);
            }
            self.saved = settings;
        }
    }

    fn apply_volumes(&mut self) {
        self.audio.set_music_volume(f32::from(self.music_volume) / 10.0);
        self.audio.set_place_volume(f32::from(self.effects_volume) / 10.0);
    }

    fn play_ui(&mut self, cue: AudioCue, volume: f32) {
        self.audio.play_ui(cue, volume * f32::from(self.effects_volume) / 10.0);
    }

    fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        // Keys released while another screen was up would otherwise stay stuck down.
        self.held = HeldKeys::default();
        self.pending = PendingInput::default();
        self.look.take_since(&mut self.look_used);
        self.sync_mouse_capture();
    }

    /// There is something to choose between, which the mouse can do too.
    fn choosing(&self) -> bool {
        let base = self.level.base();
        base.outcome == GameOutcome::Playing
            && base.hud.dialogue_active
            && base.hud.dialogue_option_keys.len() > 1
    }

    fn reading_note(&self) -> bool {
        self.level.base().hud.note.is_some()
    }

    /// Hides and holds the mouse while playing, and gives it back on every other screen and
    /// while there are replies to click.
    fn sync_mouse_capture(&mut self) {
        let choosing = self.choosing();
        let wanted = self.mode == Mode::Playing && self.focused && !choosing;
        let Some(gpu) = &self.gpu else {
            return;
        };
        if wanted == self.mouse_captured {
            return;
        }
        if wanted {
            let grabbed = gpu
                .window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| gpu.window.set_cursor_grab(CursorGrabMode::Confined));
            // Tried again next frame if the system refused, for example while still gaining focus.
            self.mouse_captured = grabbed.is_ok();
        } else {
            let _ = gpu.window.set_cursor_grab(CursorGrabMode::None);
            self.mouse_captured = false;
            if self.focused {
                // Reappear right of the menu rows, where nothing gets selected by surprise.
                let x = if choosing { gpu.config.width / 2 } else { gpu.config.width * 3 / 4 };
                let at = [x, gpu.config.height / 2];
                let _ = gpu
                    .window
                    .set_cursor_position(PhysicalPosition::new(at[0], at[1]));
                self.cursor = at.map(|v| v as f32);
            }
        }
        gpu.window.set_cursor_visible(!wanted);
    }

    /// After a lost chase the prologue resumes before the alley; otherwise the level starts over.
    fn restart(&mut self) {
        self.reached_alley &= self.level.base().outcome == GameOutcome::Defeated;
        let input = InputFrame { restart: true, ..InputFrame::default() };
        let mut audio = VolumeSink::new(&mut self.audio, self.effects_volume);
        self.level.step(input, &mut audio);
        audio.finish(&self.level);
        self.layers = CameraLayers::default();
        self.event_seen = self.level.base().visual_event_count;
        self.senses = Senses::default();
        self.shots = ShotCamera::default();
        self.shots.after_tick(self.level.shot());
        self.time_scale = 1.0;
        self.held.skip = false;
        self.interpolator.reset(&self.level.base().world);
        self.camera.reset();
        self.animator = ActorAnimator::default();
        self.motion = HudMotion::default();
        self.shake = [Vec3::ZERO; 2];
        self.feel = GameFeelState::default();
        self.hit_stop = false;
        self.look_in_flight = [0.0; 2];
        self.look.take_since(&mut self.look_used);
        self.pending = PendingInput::default();
        self.drawn = None;
        self.accumulator = 0.0;
    }

    fn toggle_locale(&mut self) {
        let hud = &mut self.level.base_mut().hud;
        hud.locale = match hud.locale {
            Locale::En => Locale::Uk,
            Locale::Uk => Locale::En,
        };
        self.update_window_title();
    }

    fn update_window_title(&self) {
        if let Some(gpu) = &self.gpu {
            let locale = self.level.base().hud.locale;
            gpu.window.set_title(gpu.overlay.tr(locale, "game.title"));
        }
    }

    fn set_reduced_flash(&mut self, on: bool) {
        self.reduced_flash = on;
        self.level.set_reduced_flash(on);
    }

    fn toggle_fullscreen(&self) {
        if let Some(gpu) = &self.gpu {
            let next = match gpu.window.fullscreen() {
                Some(_) => None,
                None => Some(Fullscreen::Borderless(None)),
            };
            gpu.window.set_fullscreen(next);
        }
    }

    /// The preset that matches the current passes, or `None` after switching single ones.
    fn quality(&self) -> Option<QualityPreset> {
        let flags = RenderFlags { hud: true, frame_warp: true, ..self.flags };
        [QualityPreset::Low, QualityPreset::Medium, QualityPreset::High]
            .into_iter()
            .find(|preset| preset.to_flags() == flags)
    }

    fn step_quality(&mut self, step: i32) {
        const PRESETS: [QualityPreset; 3] =
            [QualityPreset::Low, QualityPreset::Medium, QualityPreset::High];
        let current = self.quality().and_then(|q| PRESETS.iter().position(|p| *p == q));
        let next = current.map_or(2, |i| (i as i32 + step).rem_euclid(3) as usize);
        let RenderFlags { hud, frame_warp, .. } = self.flags;
        self.flags = RenderFlags { hud, frame_warp, ..PRESETS[next].to_flags() };
    }

    /// Whether a restart right now would resume just before the alley.
    fn restart_from_alley(&self) -> bool {
        self.reached_alley && self.level.base().outcome == GameOutcome::Defeated
    }

    fn menu_settings(&self) -> MenuSettings {
        MenuSettings {
            effects_volume: self.effects_volume,
            music_volume: self.music_volume,
            mouse_speed: self.mouse_speed,
            restart_from_alley: self.restart_from_alley(),
            reduced_flash: self.reduced_flash,
            camera_motion: self.camera_motion,
            low_lag: self.low_lag,
            vsync: self.vsync,
            frame_limit: self.frame_limit,
            frame_warp: self.flags.frame_warp,
            quality: self.quality(),
            fullscreen: self
                .gpu
                .as_ref()
                .is_some_and(|gpu| gpu.window.fullscreen().is_some()),
        }
    }

    fn use_menu_item(&mut self, item: MenuItem, step: i32) {
        match item {
            MenuItem::Resume => self.set_mode(Mode::Playing),
            MenuItem::Restart => {
                self.restart();
                self.set_mode(Mode::Playing);
            }
            MenuItem::Language => self.toggle_locale(),
            MenuItem::EffectsVolume => {
                self.effects_volume = (self.effects_volume as i32 + step).rem_euclid(11) as u8;
                self.apply_volumes();
            }
            MenuItem::MusicVolume => {
                self.music_volume = (self.music_volume as i32 + step).rem_euclid(11) as u8;
                self.apply_volumes();
            }
            MenuItem::MouseSpeed => {
                let (low, high) = MOUSE_SPEEDS;
                let next = i32::from(self.mouse_speed) + step - low;
                self.mouse_speed = (low + next.rem_euclid(high - low + 1)) as u8;
            }
            MenuItem::ReducedFlash => self.set_reduced_flash(!self.reduced_flash),
            MenuItem::CameraMotion => {
                let next = i32::from(self.camera_motion) / 50 + step;
                self.camera_motion = next.rem_euclid(3) as u8 * 50;
            }
            MenuItem::Quality => self.step_quality(step),
            MenuItem::LowLag => {
                self.low_lag = (i32::from(self.low_lag) + step).rem_euclid(3) as u8;
            }
            MenuItem::FrameWarp => self.flags.frame_warp = !self.flags.frame_warp,
            MenuItem::VSync => self.vsync = !self.vsync,
            MenuItem::FrameLimit => self.frame_limit = !self.frame_limit,
            MenuItem::Fullscreen => self.toggle_fullscreen(),
            MenuItem::Quit => self.quit = true,
        }
        self.save_settings();
        // Frames may take a different time now.
        self.pacer.relearn();
        self.stats.clear();
        if item != MenuItem::Quit {
            self.play_ui(AudioCue::DialogueClick, 0.6);
        }
    }

    // --- Input ------------------------------------------------------------------------------

    fn on_key(&mut self, code: KeyCode, pressed: bool) {
        if pressed && self.on_system_key(code) {
            return;
        }
        match self.mode {
            Mode::Start if pressed => match code {
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => self.set_mode(Mode::Playing),
                KeyCode::Escape => self.quit = true,
                _ => {}
            },
            Mode::Paused { selected } if pressed => self.on_menu_key(code, selected),
            Mode::Playing => self.on_game_key(code, pressed),
            Mode::Start | Mode::Paused { .. } => {}
        }
    }

    /// Keys that work on every screen. Returns `true` if the key was used.
    fn on_system_key(&mut self, code: KeyCode) -> bool {
        let flags = &mut self.flags;
        let (key, pass) = match code {
            KeyCode::F1 => ("ui.notice.outlines", &mut flags.outlines),
            KeyCode::F2 => ("ui.notice.fog", &mut flags.fog),
            KeyCode::F3 => ("ui.notice.cel", &mut flags.cel_banding),
            KeyCode::F5 => ("ui.notice.ssao", &mut flags.ssao),
            KeyCode::F6 => ("ui.notice.volumetric", &mut flags.volumetric_fog),
            KeyCode::F9 => {
                self.flags.frame_warp = !self.flags.frame_warp;
                self.save_settings();
                self.notice = Some(("ui.pause.frame_warp", self.flags.frame_warp, NOTICE_SECS));
                return true;
            }
            KeyCode::F4 => {
                self.toggle_locale();
                self.save_settings();
                return true;
            }
            KeyCode::F7 => {
                self.set_reduced_flash(!self.reduced_flash);
                self.save_settings();
                self.notice = Some(("ui.pause.reduced_flash", self.reduced_flash, NOTICE_SECS));
                return true;
            }
            KeyCode::F8 => {
                self.show_report = !self.show_report;
                self.stats.clear();
                return true;
            }
            KeyCode::F11 => {
                self.toggle_fullscreen();
                return true;
            }
            _ => return false,
        };
        *pass = !*pass;
        self.notice = Some((key, *pass, NOTICE_SECS));
        true
    }

    fn on_menu_key(&mut self, code: KeyCode, selected: usize) {
        let count = MenuItem::ALL.len();
        let item = MenuItem::ALL[selected.min(count - 1)];
        match code {
            KeyCode::Escape => self.set_mode(Mode::Playing),
            KeyCode::ArrowUp | KeyCode::KeyW => {
                self.mode = Mode::Paused { selected: (selected + count - 1) % count };
            }
            KeyCode::ArrowDown | KeyCode::KeyS => {
                self.mode = Mode::Paused { selected: (selected + 1) % count };
            }
            KeyCode::ArrowLeft | KeyCode::KeyA if item.is_setting() => {
                self.use_menu_item(item, -1);
            }
            KeyCode::ArrowRight | KeyCode::KeyD if item.is_setting() => {
                self.use_menu_item(item, 1);
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => {
                self.use_menu_item(item, 1);
            }
            _ => {}
        }
    }

    fn on_game_key(&mut self, code: KeyCode, pressed: bool) {
        match code {
            KeyCode::KeyW => self.held.forward = pressed,
            KeyCode::KeyS => self.held.back = pressed,
            KeyCode::KeyA => self.held.left = pressed,
            KeyCode::KeyD => self.held.right = pressed,
            KeyCode::ShiftLeft | KeyCode::ShiftRight => self.held.sprint = pressed,
            KeyCode::ControlLeft | KeyCode::ControlRight => self.held.crouch = pressed,
            KeyCode::KeyQ => self.held.observe = pressed,
            KeyCode::Space if !pressed => self.held.skip = false,
            _ if !pressed => {}
            // Only a fresh press skips, so a strike held a moment too long never does.
            KeyCode::Space if self.shots.playing() => self.held.skip = true,
            KeyCode::KeyL => self.pending.toggle_lantern = true,
            KeyCode::KeyF => self.pending.throw_bell = true,
            KeyCode::KeyE => self.pending.interact = true,
            KeyCode::Space => self.pending.strike = true,
            // The prologue is long. Mid-run, R only opens the menu on its "Start over" row.
            KeyCode::KeyR
                if self.level.is_prologue()
                    && self.level.base().outcome == GameOutcome::Playing =>
            {
                let row = MenuItem::ALL.iter().position(|item| *item == MenuItem::Restart);
                self.set_mode(Mode::Paused { selected: row.unwrap_or(0) });
            }
            KeyCode::KeyR => self.restart(),
            KeyCode::Digit1 | KeyCode::Numpad1 => self.pending.choice = Some(1),
            KeyCode::Digit2 | KeyCode::Numpad2 => self.pending.choice = Some(2),
            KeyCode::Digit3 | KeyCode::Numpad3 => self.pending.choice = Some(3),
            KeyCode::Digit4 | KeyCode::Numpad4 => self.pending.choice = Some(4),
            KeyCode::Escape if self.reading_note() => self.pending.interact = true,
            KeyCode::Escape => self.set_mode(Mode::Paused { selected: 0 }),
            _ => {}
        }
    }

    fn on_click(&mut self) {
        // Arrow areas lie on top of their row, so the last match wins.
        let hit = self.menu_hits.iter().rev().find(|h| h.contains(self.cursor));
        match (self.mode, hit.map(|h| h.click)) {
            (Mode::Playing, hit) if self.choosing() => {
                if let Some(Click::Reply(number)) = hit
                    && self.choosing_secs > REPLY_GUARD_SECS
                {
                    self.pending.choice = Some(number);
                }
            }
            (Mode::Playing, _) if self.reading_note() => self.pending.interact = true,
            (Mode::Playing, _) => self.pending.strike = true,
            (_, Some(Click::Menu { item, step })) => self.use_menu_item(item, step),
            (_, Some(Click::Reply(_))) => {}
            (Mode::Start, None) => self.set_mode(Mode::Playing),
            (Mode::Paused { .. }, None) => {}
        }
    }

    fn on_cursor_moved(&mut self, at: [f32; 2]) {
        self.cursor = at;
        if let Mode::Paused { selected } = &mut self.mode
            && let Some(hit) = self.menu_hits.iter().find(|h| h.contains(at))
            && let Click::Menu { item: pointed, .. } = hit.click
            && let Some(row) = MenuItem::ALL.iter().position(|item| *item == pointed)
        {
            *selected = row;
        }
    }

    // --- Simulation -------------------------------------------------------------------------

    fn advance(&mut self, dt: f32) {
        self.accumulator += dt;
        let was_playing = self.level.base().outcome == GameOutcome::Playing;
        let mut ticked = false;
        while self.accumulator >= FIXED_DT {
            self.accumulator -= FIXED_DT;
            self.tick();
            ticked = true;
        }
        if ticked {
            self.interpolator.after_ticks(&self.level.base().world);
            self.feel_events();
        }
        if was_playing && self.level.base().outcome == GameOutcome::Defeated {
            self.deaths += 1;
        }
        if let Level::Prologue(session) = &self.level {
            self.reached_alley |= session.director.beat >= PrologueBeat::StalkerChase;
        }
    }

    /// Lets the camera react to what has happened since it last looked.
    fn feel_events(&mut self) {
        let base = self.level.base();
        if base.visual_event_count < self.event_seen {
            self.event_seen = 0;
        }
        let player = &base.world.players[&base.player_id()];
        for event in base.visual_events.iter().filter(|e| e.seq > self.event_seen) {
            self.layers.event(event, base.player_pos(), player.yaw);
        }
        self.event_seen = base.visual_event_count;
    }

    fn look_speed(&self) -> f32 {
        LOOK_RADIANS_PER_COUNT * f32::from(self.mouse_speed) / 10.0
    }

    /// Turns raw counts into a turn and a tilt. No smoothing and no acceleration.
    fn look_angles(&self, counts: [f64; 2]) -> [f32; 2] {
        counts.map(|c| -(c as f32) * self.look_speed())
    }

    fn tick(&mut self) {
        self.interpolator.before_tick(&self.level.base().world);
        if !self.level.is_prologue() {
            // Stage 1 leaves shake and hit-stop to the window.
            let feel = self.feel.step(FIXED_DT, false);
            self.shake = [self.shake[1], feel.camera_offset];
            self.hit_stop = feel.hit_stop_active;
            if self.hit_stop {
                // The next tick simply comes a little later. Presses wait for it in `pending`.
                let mut audio = VolumeSink::new(&mut self.audio, self.effects_volume);
                audio.update(FIXED_DT);
                audio.finish(&self.level);
                return;
            }
        }

        let turn = self.look.take_since(&mut self.look_used);
        let look_delta = self.look_angles(turn);
        let axis = |plus: bool, minus: bool| f32::from(i8::from(plus) - i8::from(minus));
        let input = if self.shots.playing() {
            // A shot is watched, not played: nothing but the skip key gets through.
            InputFrame { skip_scene: self.held.skip, ..InputFrame::default() }
        } else {
            InputFrame {
                move_axis: [
                    axis(self.held.right, self.held.left),
                    axis(self.held.forward, self.held.back),
                ],
                look_delta,
                sprint: self.held.sprint,
                crouch: self.held.crouch,
                toggle_lantern: self.pending.toggle_lantern,
                throw_bell: self.pending.throw_bell,
                interact: self.pending.interact,
                observe: self.held.observe,
                strike: self.pending.strike,
                restart: false,
                toggle_locale: false,
                dialogue_choice: self.pending.choice,
                skip_scene: false,
            }
        };
        let impacts_before = self.level.base().impact_seq;
        let mut audio = VolumeSink::new(&mut self.audio, self.effects_volume);
        self.level.step(input, &mut audio);
        if let Some((state, nearest)) = audio.finish(&self.level) {
            (self.music, self.nearest) = (state, nearest);
        }
        self.pending = PendingInput::default();
        self.shots.after_tick(self.level.shot());
        if !self.shots.playing() {
            self.held.skip = false;
        }

        match &self.level {
            Level::ProvingGround(session) => {
                if session.impact_seq != impacts_before {
                    self.feel
                        .trigger_impact(session.impact_power, &AccessibilityConfig::default());
                }
            }
            Level::Prologue(session) => {
                self.shake = [self.shake[1], session.last_feel.camera_offset];
                self.hit_stop = session.last_feel.hit_stop_active;
                // The session keeps what it was given during a hit-stop and applies it afterwards.
                // Until then the camera has to add that turn itself.
                if self.hit_stop {
                    self.look_in_flight[0] += input.look_delta[0];
                    self.look_in_flight[1] += input.look_delta[1];
                } else {
                    self.look_in_flight = [0.0; 2];
                }
            }
        }
    }

    // --- Drawing ----------------------------------------------------------------------------

    /// Slow drift around the level's first camera, behind the start screen.
    fn start_view(&self) -> Option<CameraView> {
        let shot = self.level.base().spec.cameras.first()?;
        let forward = (shot.target - shot.eye).normalize_or_zero();
        let right = forward.cross(Vec3::Y).normalize_or_zero();
        let drift = right * (self.ui_time * 0.16).sin() * 0.45;
        Some(CameraView {
            eye: shot.eye + drift,
            target: shot.target,
            fov_y_deg: shot.fov_y_deg,
            roll_deg: 0.0,
            inside_player: false,
            reach: 0.0,
        })
    }

    fn player_view(&mut self, feet: Vec3, alpha: f32, dt: f32) -> CameraView {
        let unused = self.look_angles(self.look.peek(&self.look_used));
        let look = [unused[0] + self.look_in_flight[0], unused[1] + self.look_in_flight[1]];
        let strength = f32::from(self.camera_motion) / 100.0;
        let base = self.level.base_mut();
        // Barricades may have fallen during the last tick.
        base.physics.refresh_queries();
        let player = &base.world.players[&base.player_id()];
        let velocity = base.world.velocities.get(&base.player_id()).map_or(Vec3::ZERO, |v| v.0);
        // Mouse motion shows at once, before the simulation has used it.
        let yaw = player.yaw + look[0];
        let motion = Motion {
            velocity,
            yaw,
            sprinting: player.sprinting,
            crouching: player.crouching,
            observing: self.held.observe,
            hunted: base.hud.alert_state == AlertState::Chasing,
            nearest: self.nearest,
            stamina: base.hud.stamina_ratio,
            health: base.hud.health_ratio,
            contagion: base.hud.contagion_intensity,
            strength,
            reduced_flash: self.reduced_flash,
            // The body is lowest shortly after a foot lands.
            stride: self
                .animator
                .player_step()
                .map(|s| (s.phase + f32::from(u8::from(s.left)) + 0.3) * 0.5),
        };
        let subject = CameraSubject {
            feet,
            yaw,
            pitch: (player.pitch + look[1]).clamp(PITCH_LIMITS.0, PITCH_LIMITS.1),
            crouching: player.crouching,
            offset: self.layers.update(&motion, dt),
            seated: is_seated(player.activity),
        };
        // The follow camera keeps up during a shot, so it is in place when the shot ends.
        let follow = self.camera.update(&base.physics, subject, dt);
        let mut view = self.shots.view(&base.physics, follow, alpha, dt, self.reduced_flash);
        let shake = self.shake[0].lerp(self.shake[1], alpha)
            * if self.reduced_flash { SHAKE_STRENGTH.1 } else { SHAKE_STRENGTH.0 }
            * strength;
        view.eye += shake;
        view.target += shake;
        view
    }

    /// Seconds since the window began.
    fn now(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64()
    }

    /// One pass of the window: a new frame, or under a frame limit the last one turned once more.
    /// The first half of a frame does everything that does not need the mouse, then waits for the
    /// best moment. Only then is the mouse read, the camera turned and the scene handed over.
    fn draw_frame(&mut self) {
        if self.between_frames() {
            return;
        }
        if let Some(frame) = self.prepare_frame() {
            self.finish_frame(frame);
        }
    }

    /// `--fps-limit`: whether the next scene is not due yet.
    fn between_frames(&mut self) -> bool {
        let now = self.now();
        let Some(cap) = &mut self.cap else {
            return false;
        };
        let wait = cap.wait(now);
        let fill = self.flags.frame_warp && self.mode == Mode::Playing;
        // A filling picture waits for the monitor. If the scene is due before that is over, it goes
        // first, or it would always come one picture late.
        if wait > if fill { self.pacer.refresh * 0.5 } else { 0.0 } {
            if !fill || !self.fill_with_warp() {
                std::thread::sleep(Duration::from_secs_f64(wait.min(0.002)));
            }
            return true;
        }
        cap.begin(now);
        false
    }

    /// Shows the last scene from the newest camera angle. Returns false if it could not.
    fn fill_with_warp(&mut self) -> bool {
        if !self.gpu.as_ref().is_some_and(|gpu| gpu.pipeline.warps()) {
            return false;
        }
        let Some(drawn) = self.drawn else { return false };
        if let Some(gpu) = &mut self.gpu {
            gpu.wait_for_older_frames();
        }
        let Some(surface) = self.acquire() else { return false };
        let output = surface.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let Some(overlay) = self.encode_overlay(&output, true) else { return false };
        self.warp_and_show(surface, &output, overlay, &drawn);
        true
    }

    /// Takes in mouse motion that has arrived since the last events.
    fn poll_mouse(&mut self) {
        if self.mouse_captured && self.focused {
            self.look.poll_mouse();
        }
    }

    /// First half of a frame: everything but the camera. Ends at the moment to read the mouse.
    /// `None` when there is no picture to draw into right now.
    fn prepare_frame(&mut self) -> Option<PreparedFrame> {
        self.sync_mouse_capture();
        self.set_up_pacing();
        let surface = self.acquire()?;
        let acquired = self.now();
        let raw_dt = (acquired - self.last_frame) as f32;
        self.last_frame = acquired;
        let frame_dt = self.clock.step(raw_dt);
        self.ui_time += frame_dt;

        // Only the running game moves. The start screen lets characters breathe but not act.
        let playing = self.mode == Mode::Playing;
        if playing {
            self.play(frame_dt);
        } else {
            // Music goes on behind the menus, and its slider can be heard at once.
            self.audio.set_layer(uc_audio::Layer::RunWind, 0.0);
            self.audio.update(frame_dt);
        }
        if let Some((key, on, left)) = self.notice {
            let left = left - frame_dt;
            self.notice = (left > 0.0).then_some((key, on, left));
        }
        self.run_trial(frame_dt);

        let alpha = (self.accumulator / FIXED_DT).clamp(0.0, 1.0);
        let player_id = self.level.base().player_id();
        let base = self.level.base();
        let world = self.interpolator.world_at(alpha)?;
        let feet = world.transforms.get(&player_id)?.position;
        // The body may have been left out of the previous frame. The animator must always see it.
        if let Some(mesh) = base.world.mesh_assets.get(&player_id) {
            world.mesh_assets.insert(player_id, mesh.clone());
        }
        if let Some(mesh) = base.world.meshes.get(&player_id) {
            world.meshes.insert(player_id, *mesh);
        }
        // Poses come from the same in-between world that is drawn, and freeze while paused.
        let frozen = matches!(self.mode, Mode::Paused { .. }) || (playing && self.hit_stop);
        let animation_dt = if frozen { 0.0 } else { frame_dt * self.time_scale };
        if playing {
            self.picture_time += animation_dt;
        }
        self.animator.hear(world, &base.visual_events);
        if let Some(last) = &self.drawn {
            // The new camera is not known yet, so the last one is used with room for a fast turn.
            let config = &self.gpu.as_ref()?.config;
            let aspect = config.width as f32 / config.height.max(1) as f32;
            let fov = (last.view.fov_y_deg + 40.0).min(140.0);
            self.animator.set_view(last.view.eye, last.view.target, fov, aspect);
        }
        self.animator.update(world, animation_dt);

        self.drift = match self.drawn {
            Some(last) if playing && feet.distance(last.feet) < 1.0 => {
                (feet - last.feet) / raw_dt.max(0.001)
            }
            _ => Vec3::ZERO,
        };

        let output = surface.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let overlay = self.encode_overlay(&output, playing)?;

        let ready = self.now();
        let begin = self.pacer.begin_at(acquired, ready);
        if begin > ready {
            let at = self.epoch + Duration::from_secs_f64(begin);
            let gpu = self.gpu.as_ref()?;
            // A card that has run out of work must not wait for a wrong guess.
            let limited = self.pacer.limit.is_some();
            let starved = || {
                !limited && !self.pacer.blocking && {
                    gpu.device.poll(wgpu::Maintain::Poll);
                    gpu.is_idle()
                }
            };
            wait_until(at, self.pacer.mode == LowLag::Boost, starved);
        }
        let began = self.now();
        self.pacer.began(began);
        if self.gpu.as_ref()?.is_idle() {
            self.pacer.card_idle(began);
        }
        Some(PreparedFrame {
            surface,
            output,
            overlay,
            feet,
            alpha,
            view_dt: if playing { frame_dt } else { 0.0 },
            raw_dt,
            acquired,
            began,
            waited: began - ready,
        })
    }

    /// Takes the settings and the newest measurements to the pacer.
    fn set_up_pacing(&mut self) {
        let now = self.now();
        let Some(gpu) = &mut self.gpu else {
            return;
        };
        gpu.set_vsync(self.vsync);
        let guard = self.flags.frame_warp.then(|| warp::guard_for(self.cap.as_ref()));
        if gpu.pipeline.warps() != guard.is_some() {
            self.pacer.relearn();
        }
        gpu.pipeline.set_frame_warp(&gpu.device, guard);
        let waited = gpu.wait_for_older_frames();
        for secs in gpu.gpu_times() {
            self.pacer.gpu_took(secs);
        }
        if waited {
            self.pacer.one_frame_left(self.epoch.elapsed().as_secs_f64());
        }
        if now - self.refresh_known > 1.0 {
            // The window may have moved to another monitor.
            self.refresh_known = now;
            self.pacer.refresh = gpu.refresh_secs();
        }
        self.pacer.blocking = gpu.blocking();
        self.pacer.mode = LowLag::from_setting(self.low_lag);
        self.pacer.limit = if self.mode != Mode::Playing {
            // Nobody gains anything from a menu drawn hundreds of times a second.
            (!self.pacer.blocking).then_some(self.pacer.refresh)
        } else {
            self.frame_limit.then(|| limit_below(1.0 / self.pacer.refresh))
        };
    }

    fn acquire(&mut self) -> Option<wgpu::SurfaceTexture> {
        let gpu = self.gpu.as_mut()?;
        match gpu.surface.get_current_texture() {
            Ok(frame) => return Some(frame),
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                gpu.surface.configure(&gpu.device, &gpu.config);
            }
            Err(wgpu::SurfaceError::OutOfMemory) => {
                eprintln!("[render] the graphics card ran out of memory");
                self.quit = true;
            }
            Err(err) => eprintln!("[render] skipped a frame: {err}"),
        }
        // Do not spin while the system sorts itself out.
        std::thread::sleep(Duration::from_millis(5));
        None
    }

    /// One frame of the running game, except for its picture.
    fn play(&mut self, frame_dt: f32) {
        self.advance(frame_dt);
        let hud = &self.level.base().hud;
        self.motion.update(hud, frame_dt);
        let ease = 1.0 - (-10.0 * frame_dt).exp();
        self.time_scale += (hud.time_scale.clamp(0.0, 1.0) - self.time_scale) * ease;
        self.audio.set_time_scale(self.time_scale);
        self.choosing_secs = if self.choosing() { self.choosing_secs + frame_dt } else { 0.0 };
        let events = self.motion.take_events();
        if events.card_done {
            self.play_ui(AudioCue::TutorialDone, 0.55);
        }
        if events.bars_moved {
            self.play_ui(AudioCue::BarsWhoosh, 0.45);
        }
        if events.paper {
            self.play_ui(AudioCue::PaperTurn, 0.6);
        }
        let base = self.level.base();
        let feet = base.player_pos();
        let scene = Scene {
            feet,
            space: self.camera.surroundings(),
            spot: Spot::at(&base.spec, feet),
            rush: self.layers.rush(),
            stamina: base.hud.stamina_ratio,
            city: self.level.is_prologue()
                && base.hud.daylight < 0.5
                && base.outcome == GameOutcome::Playing,
            music: self.music,
            nearest: self.nearest,
        };
        let level = f32::from(self.effects_volume) / 10.0;
        self.senses.update(&mut self.audio, &scene, level, frame_dt);
    }

    fn encode_overlay(
        &mut self,
        output: &wgpu::TextureView,
        playing: bool,
    ) -> Option<wgpu::CommandBuffer> {
        let settings = self.menu_settings();
        let base = self.level.base();
        let screen = match self.mode {
            Mode::Start => OverlayScreen::Start { level_title_key: self.level.title_key() },
            Mode::Playing if self.level.is_prologue() && base.outcome != GameOutcome::Playing => {
                OverlayScreen::PrologueOutcome { from_alley: settings.restart_from_alley }
            }
            Mode::Playing => OverlayScreen::Playing,
            Mode::Paused { selected } => OverlayScreen::Paused { selected, settings },
        };
        let gpu = self.gpu.as_mut()?;
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("overlay_encoder"),
        });
        // Menus stay visible even when the in-game overlay is switched off.
        if self.flags.hud || !playing {
            let drawn = gpu.overlay.draw(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                output,
                [gpu.config.width, gpu.config.height],
                &OverlayFrame {
                    hud: &base.hud,
                    motion: &self.motion,
                    screen: &screen,
                    notice: self.notice.map(|(key, on, left)| Notice {
                        key,
                        on,
                        alpha: (left / 0.5).min(1.0),
                    }),
                    time_secs: self.ui_time,
                    reduced_flash: self.reduced_flash,
                    deaths: self.deaths,
                    live: LiveInfo {
                        cursor: (!self.mouse_captured).then_some(self.cursor),
                        rush: self.layers.rush() * f32::from(self.camera_motion) / 100.0,
                        report: self.show_report.then_some(self.report),
                    },
                },
            );
            self.menu_hits = drawn.hits;
        }
        Some(encoder.finish())
    }

    /// Second half of a frame: the camera with the newest mouse motion, then off to the card.
    fn finish_frame(&mut self, frame: PreparedFrame) {
        let PreparedFrame { surface, output, overlay, feet, alpha, view_dt, began, .. } = frame;
        let low_lag = self.pacer.mode != LowLag::Off;
        if low_lag {
            self.poll_mouse();
        }
        // Without low lag the mouse was last read before the first half.
        let mut sampled = if low_lag { self.now() } else { frame.acquired };
        let view = match self.start_view() {
            Some(view) if self.mode == Mode::Start => view,
            _ => self.player_view(feet, alpha, view_dt),
        };
        let player_id = self.level.base().player_id();
        let contagion = self.level.base().hud.contagion_intensity;
        let (Some(world), Some(gpu)) = (self.interpolator.world_at(alpha), &mut self.gpu) else {
            return;
        };
        if view.inside_player {
            // Backed into a corner: leave the player's own body out of this frame.
            world.mesh_assets.remove(&player_id);
            world.meshes.remove(&player_id);
        }
        let warping = gpu.pipeline.warps();
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("window_encoder"),
        });
        gpu.pipeline.mood = SceneMood::from(&self.level.base().hud);
        gpu.pipeline.encode_world(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            RenderPassInput {
                output_view: (!warping).then_some(&output),
                world,
                eye: view.eye,
                target: view.target,
                up: view.up(),
                fov_y_deg: view.fov_y_deg,
                flags: self.flags,
                post_fx: PostEffectsState {
                    contagion_intensity: contagion,
                    time_secs: if self.mode == Mode::Start {
                        self.ui_time
                    } else {
                        self.picture_time
                    },
                    reduced_flash: self.reduced_flash,
                },
                hud_quads: &[],
                poses: self.animator.poses(),
            },
        );
        gpu.send_scene(encoder.finish());
        let sent = self.now();
        self.pacer.submitted(began, sent);
        let drawn = Drawn { view, feet, alpha, at: frame.acquired };
        self.drawn = Some(drawn);
        let handed = if warping {
            let (read, handed) = self.warp_and_show(surface, &output, overlay, &drawn);
            self.pacer.latched(f64::from(frame.raw_dt));
            sampled = read;
            handed
        } else {
            self.show(surface, [overlay], sent)
        };
        self.stats.add(FrameSample {
            frame: frame.raw_dt,
            cpu: (handed - sampled) as f32,
            wait: frame.waited as f32,
            lag: self.pacer.lag_estimate(sampled) as f32,
        });
        if handed - self.report_at > 0.25 {
            self.report_at = handed;
            self.report = self.stats.report(self.pacer.gpu_secs(), self.pacer.late_frames);
        }
    }

    /// Last part of every frame. `read` is when the mouse was last read, if that belongs to it.
    fn show(
        &mut self,
        surface: wgpu::SurfaceTexture,
        work: impl IntoIterator<Item = wgpu::CommandBuffer>,
        read: f64,
    ) -> f64 {
        let (pacer, epoch) = (&mut self.pacer, self.epoch);
        let mut handed = read;
        if let Some(gpu) = &mut self.gpu {
            gpu.end_frame(surface, work, || {
                handed = epoch.elapsed().as_secs_f64();
                pacer.finished(read, handed);
            });
        }
        handed
    }

    /// Frame Warp: records the turn of the finished scene, waits until the card is nearly done
    /// with it, and only then looks where the mouse is. Returns when it looked, and when the work
    /// was handed over.
    fn warp_and_show(
        &mut self,
        surface: wgpu::SurfaceTexture,
        output: &wgpu::TextureView,
        overlay: wgpu::CommandBuffer,
        drawn: &Drawn,
    ) -> (f64, f64) {
        let Some(gpu) = &self.gpu else {
            return (drawn.at, drawn.at);
        };
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("warp_encoder"),
        });
        gpu.pipeline.encode_warp(&mut encoder, output);
        let warp = encoder.finish();

        let now = self.now();
        let latch = self.pacer.latch_at(now);
        if latch > now {
            let at = self.epoch + Duration::from_secs_f64(latch);
            wait_until(at, self.pacer.mode == LowLag::Boost, || false);
        }
        self.poll_mouse();
        let read = self.now();
        let aim = self.newest_aim(drawn);
        if let Some(gpu) = &self.gpu {
            gpu.pipeline.aim_warp(&gpu.queue, &aim);
        }
        (read, self.show(surface, [warp, overlay], read))
    }

    fn newest_aim(&mut self, drawn: &Drawn) -> WarpAim {
        let pose = |v: &CameraView| Pose {
            eye: v.eye,
            target: v.target,
            fov_y_deg: v.fov_y_deg,
            roll_deg: v.roll_deg,
        };
        let mut aim = WarpAim {
            drawn: pose(&drawn.view),
            newest: pose(&drawn.view),
            hero_feet: [drawn.feet; 2],
            strength: 0.0,
            use_depth: self.quality() != Some(QualityPreset::Low),
        };
        // Menus, fades, the end of a run and cinematic shots hold the picture still.
        let steering = self.mode == Mode::Playing
            && self.level.base().outcome == GameOutcome::Playing
            && !self.shots.playing();
        if !steering {
            return aim;
        }
        // Between two slow frames the hero keeps walking, and the world has to move past them.
        let age = (self.now() - drawn.at) as f32;
        let feet = if self.cap.is_some() && !self.hit_stop {
            drawn.feet + self.drift * age.min(0.1)
        } else {
            drawn.feet
        };
        // Asks the camera what it would do, without letting any time pass for it.
        let kept = self.camera.clone();
        let newest = self.player_view(feet, drawn.alpha, 0.0);
        self.camera = kept;
        aim.newest = pose(&newest);
        aim.hero_feet[1] = feet;
        aim.strength = warp::wall_fade(drawn.view.reach, newest.reach);
        aim
    }

    /// Moves a measurement on: some time to settle, then some time that counts.
    fn run_trial(&mut self, dt: f32) {
        const SETTLE: f32 = 1.5;
        let Some(trial) = &mut self.trial else {
            return;
        };
        let before = trial.left;
        trial.left -= dt;
        // A slow look around, as a hand would do it.
        self.look.add((2.0, 0.0), true);
        if before > trial.secs && trial.left <= trial.secs {
            self.stats.clear();
            self.pacer.late_frames = 0;
        }
        if trial.left > 0.0 {
            return;
        }
        if trial.next > 0 {
            let report = self.stats.report(self.pacer.gpu_secs(), self.pacer.late_frames);
            trial.done.push((trial.tests[trial.next - 1], report));
        }
        match trial.tests.get(trial.next) {
            Some(test) => {
                trial.next += 1;
                trial.left = trial.secs + SETTLE;
                (self.low_lag, self.vsync) = (test.low_lag, test.vsync);
                self.pacer.relearn();
                if let Some(gpu) = &mut self.gpu {
                    gpu.plain_vsync = test.plain_vsync;
                }
                self.flags.frame_warp = test.frame_warp;
            }
            None => self.quit = true,
        }
    }

    // --- Window events ----------------------------------------------------------------------

    fn on_window_event(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.quit = true,
            WindowEvent::Resized(size) => {
                self.minimized = size.width == 0 || size.height == 0;
                if let Some(gpu) = &mut self.gpu
                    && !self.minimized
                {
                    gpu.resize(size.width, size.height);
                    self.pacer.relearn();
                    // The old picture is gone, so there is nothing to turn until the next scene.
                    self.drawn = None;
                }
            }
            WindowEvent::RedrawRequested if !self.minimized && self.gpu.is_some() => {
                self.draw_frame();
            }
            // A measurement takes nothing from the player and runs on without the focus.
            _ if self.trial.is_some() => {}
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                if !focused && self.mode == Mode::Playing {
                    self.set_mode(Mode::Paused { selected: 0 });
                }
                self.sync_mouse_capture();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.on_cursor_moved([position.x as f32, position.y as f32]);
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => self.on_click(),
            WindowEvent::KeyboardInput { event, .. } => {
                // Holding a key must not throw every bell or answer twice.
                if let PhysicalKey::Code(code) = event.physical_key
                    && !event.repeat
                {
                    self.on_key(code, event.state == ElementState::Pressed);
                }
            }
            _ => {}
        }
    }
}

/// A frame that only lacks the camera.
struct PreparedFrame {
    surface: wgpu::SurfaceTexture,
    output: wgpu::TextureView,
    overlay: wgpu::CommandBuffer,
    /// Where the hero is drawn.
    feet: Vec3,
    alpha: f32,
    view_dt: f32,
    raw_dt: f32,
    acquired: f64,
    began: f64,
    waited: f64,
}

impl ApplicationHandler for GameApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_some() {
            return;
        }
        let mut attrs = Window::default_attributes()
            .with_title("The Unquenched")
            .with_inner_size(LogicalSize::new(1280.0, 720.0))
            .with_min_inner_size(LogicalSize::new(800.0, 450.0));
        if let Some(trial) = &self.trial {
            attrs = attrs
                .with_active(false)
                .with_window_level(WindowLevel::AlwaysOnBottom)
                .with_inner_size(PhysicalSize::new(trial.size[0], trial.size[1]));
        }
        let window = match event_loop.create_window(attrs) {
            Ok(window) => Arc::new(window),
            Err(err) => {
                eprintln!("[render] could not open a window: {err}");
                self.quit = true;
                return;
            }
        };
        match GpuWindow::new(window, &self.level.base().spec, self.vsync) {
            Ok(gpu) => {
                if self.trial.is_some() {
                    println!(
                        "{} ({:?}), {:.1} Hz, {}x{}",
                        gpu.adapter.name,
                        gpu.adapter.backend,
                        1.0 / gpu.refresh_secs(),
                        gpu.config.width,
                        gpu.config.height
                    );
                }
                self.gpu = Some(gpu);
                self.update_window_title();
                self.last_frame = self.now();
            }
            Err(err) => {
                self.fatal_error = Some(err);
                self.quit = true;
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.quit {
            event_loop.exit();
        } else if self.minimized {
            event_loop.set_control_flow(ControlFlow::Wait);
        } else if let Some(gpu) = &self.gpu {
            event_loop.set_control_flow(ControlFlow::Poll);
            gpu.window.request_redraw();
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event {
            let wanted = self.mouse_captured
                && self.level.base().outcome == GameOutcome::Playing
                && !self.shots.playing();
            self.look.add(delta, wanted);
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        self.on_window_event(event);
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // The surface must go before the window system does.
        self.gpu = None;
    }
}
