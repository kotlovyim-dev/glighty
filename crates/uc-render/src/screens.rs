//! Layout of the in-game overlay and of the start, pause, death and victory screens.
//!
//! Positions are in design units: 1080 units tall at a 1080p window. Ember orange appears here
//! only for damage and danger; every state that uses it also differs in shape or wording.

use uc_core::{AlertState, GameOutcome, ItemKind, Locale};
use uc_ui::{CardView, HudMotion, HudState, ItemStrip, NoteCard, split_key_hint};

use crate::QualityPreset;
use crate::app::FrameReport;
use crate::overlay::{Canvas, Notice, OverlayFrame, Rgb, Shape, Translator};
use crate::text::FontRole::{Label, LabelBold, Story, StoryBold};

const INK: Rgb = [0.035, 0.033, 0.038];
const BONE: Rgb = [0.91, 0.88, 0.81];
const ASH: Rgb = [0.70, 0.68, 0.64];
const PAPER: Rgb = [0.86, 0.82, 0.73];
const PAPER_INK: Rgb = [0.10, 0.09, 0.09];
const PAPER_FADED: Rgb = [0.30, 0.27, 0.24];
const EMBER: Rgb = [0.96, 0.40, 0.10];
/// Lighter ember for words, which need more contrast than bars.
const EMBER_TEXT: Rgb = [1.0, 0.58, 0.28];
/// Opacity of the ink behind text.
const STRIP: f32 = 0.92;

const MARGIN: f32 = 48.0;
const LOW_HEALTH: f32 = 0.35;

/// Settings shown in the pause menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuSettings {
    /// Sound effect volume in tenths, 0 to 10.
    pub effects_volume: u8,
    /// Music volume in tenths, 0 to 10.
    pub music_volume: u8,
    /// Mouse speed in tenths, 2 to 20. 10 is the normal speed.
    pub mouse_speed: u8,
    /// Restarting resumes just before the alley instead of starting the level over.
    pub restart_from_alley: bool,
    pub reduced_flash: bool,
    /// How much the camera moves by itself, in percent.
    pub camera_motion: u8,
    /// 0 off, 1 on, 2 on with boost.
    pub low_lag: u8,
    pub vsync: bool,
    pub frame_limit: bool,
    pub frame_warp: bool,
    /// `None` when single passes were switched by hand.
    pub quality: Option<QualityPreset>,
    pub fullscreen: bool,
}

impl Default for MenuSettings {
    fn default() -> Self {
        Self {
            effects_volume: 10,
            music_volume: 10,
            mouse_speed: 10,
            restart_from_alley: false,
            reduced_flash: false,
            camera_motion: 100,
            low_lag: 1,
            vsync: true,
            frame_limit: false,
            frame_warp: true,
            quality: Some(QualityPreset::High),
            fullscreen: false,
        }
    }
}

/// Rows of the pause menu, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Resume,
    Restart,
    Language,
    EffectsVolume,
    MusicVolume,
    MouseSpeed,
    CameraMotion,
    ReducedFlash,
    Quality,
    LowLag,
    FrameWarp,
    VSync,
    FrameLimit,
    Fullscreen,
    Quit,
}

impl MenuItem {
    pub const ALL: [MenuItem; 15] = [
        MenuItem::Resume,
        MenuItem::Restart,
        MenuItem::Language,
        MenuItem::EffectsVolume,
        MenuItem::MusicVolume,
        MenuItem::MouseSpeed,
        MenuItem::CameraMotion,
        MenuItem::ReducedFlash,
        MenuItem::Quality,
        MenuItem::LowLag,
        MenuItem::FrameWarp,
        MenuItem::VSync,
        MenuItem::FrameLimit,
        MenuItem::Fullscreen,
        MenuItem::Quit,
    ];

    fn key(self) -> &'static str {
        match self {
            MenuItem::Resume => "ui.pause.resume",
            MenuItem::Restart => "ui.pause.restart",
            MenuItem::Language => "ui.pause.language",
            MenuItem::EffectsVolume => "ui.pause.volume",
            MenuItem::MusicVolume => "ui.pause.music",
            MenuItem::MouseSpeed => "ui.pause.mouse_speed",
            MenuItem::ReducedFlash => "ui.pause.reduced_flash",
            MenuItem::Quality => "ui.pause.quality",
            MenuItem::CameraMotion => "ui.pause.camera_motion",
            MenuItem::LowLag => "ui.pause.low_lag",
            MenuItem::FrameWarp => "ui.pause.frame_warp",
            MenuItem::VSync => "ui.pause.vsync",
            MenuItem::FrameLimit => "ui.pause.frame_limit",
            MenuItem::Fullscreen => "ui.pause.fullscreen",
            MenuItem::Quit => "ui.pause.quit",
        }
    }

    /// Settings change with left and right; the other rows act when confirmed.
    pub fn is_setting(self) -> bool {
        !matches!(self, MenuItem::Resume | MenuItem::Restart | MenuItem::Quit)
    }
}

/// What covers the game right now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OverlayScreen {
    /// The game itself. Death and victory follow from [`HudState::outcome`].
    Playing,
    /// Death or victory in the prologue, which has its own ending and a checkpoint.
    PrologueOutcome { from_alley: bool },
    Start { level_title_key: &'static str },
    Paused { selected: usize, settings: MenuSettings },
}

/// What a click does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Click {
    /// `step` is -1 on the left arrow of a setting, otherwise 1.
    Menu { item: MenuItem, step: i32 },
    /// An answer in a dialogue, counted from 1.
    Reply(u8),
}

/// Clickable area in window pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MenuHit {
    pub(crate) click: Click,
    pub(crate) rect: [f32; 4],
}

impl MenuHit {
    pub(crate) fn contains(&self, at: [f32; 2]) -> bool {
        let [x, y, w, h] = self.rect;
        (x..x + w).contains(&at[0]) && (y..y + h).contains(&at[1])
    }
}

pub(crate) fn compose(c: &mut Canvas, tr: &Translator, frame: &OverlayFrame) -> Vec<MenuHit> {
    let mut hits = Vec::new();
    match frame.screen {
        OverlayScreen::Playing | OverlayScreen::PrologueOutcome { .. } => {
            match frame.hud.outcome {
                GameOutcome::Playing => hud(c, tr, frame, &mut hits),
                outcome => outcome_screen(c, tr, frame, outcome),
            }
        }
        OverlayScreen::Start { level_title_key } => {
            start_screen(c, tr, frame, level_title_key, &mut hits);
        }
        OverlayScreen::Paused { selected, settings } => {
            pause_screen(c, tr, frame, *selected, settings, &mut hits);
        }
    }
    if let Some(notice) = &frame.notice {
        notice_line(c, tr, notice);
    }
    if let Some(report) = &frame.live.report {
        debug_line(c, tr, report);
    }
    hits
}

fn ink_strip(c: &mut Canvas, rect: [f32; 4], alpha: f32, seed: f32) {
    let fray = (rect[3] * 0.55).min(48.0);
    c.shape(Shape::Ink { fray, rough: 5.0, seed }, rect, INK, alpha);
}

/// Draws a key cap centred on `center_y` and returns its width.
fn key_cap(c: &mut Canvas, x: f32, center_y: f32, size: f32, key: &str) -> f32 {
    let text_width = c.measure(LabelBold, size, key);
    let height = size * 1.55;
    let width = (text_width + size * 0.9).max(height);
    let rect = [x, center_y - height * 0.5, width, height];
    c.shape(Shape::RoundBox { radius: size * 0.28 }, rect, BONE, 0.96);
    c.text_centered(LabelBold, size, [x + width * 0.5, center_y], INK, 1.0, key);
    width
}

fn key_cap_width(c: &Canvas, size: f32, key: &str) -> f32 {
    (c.measure(LabelBold, size, key) + size * 0.9).max(size * 1.55)
}

fn bar(c: &mut Canvas, rect: [f32; 4], ratio: f32, rgb: Rgb) {
    let [x, y, w, h] = rect;
    c.shape(Shape::Solid, [x - 1.5, y - 1.5, w + 3.0, h + 3.0], INK, 0.95);
    c.shape(Shape::Solid, rect, BONE, 0.20);
    c.shape(Shape::Solid, [x, y, w * ratio.clamp(0.0, 1.0), h], rgb, 1.0);
}

// ---------------------------------------------------------------------------------------------
// In-game overlay
// ---------------------------------------------------------------------------------------------

fn hud(c: &mut Canvas, tr: &Translator, frame: &OverlayFrame, hits: &mut Vec<MenuHit>) {
    let (hud, motion) = (frame.hud, frame.motion);
    if frame.live.rush > 0.02 && !frame.reduced_flash {
        let full = [0.0, 0.0, c.width, c.height];
        let time = frame.time_secs.rem_euclid(600.0);
        c.shape(Shape::Rush { strength: frame.live.rush.min(1.0), time }, full, BONE, 0.42);
    }
    let note = motion.note();
    let reading = note.as_ref().map_or(0.0, |(_, alpha)| *alpha);
    // Everything steps back while a cinematic moment plays or a note is read.
    let shown = (1.0 - smooth(motion.letterbox())) * (1.0 - reading);
    if shown > 0.0 {
        c.master = shown;
        widgets(c, tr, frame, hits);
        c.master = 1.0;
    }
    if let Some((note, alpha)) = note {
        note_page(c, tr, note, alpha);
    }
    letterbox(c, motion);
    subtitle(c, tr, motion);
    skip_hint(c, tr, hud, motion);
}

fn widgets(c: &mut Canvas, tr: &Translator, frame: &OverlayFrame, hits: &mut Vec<MenuHit>) {
    let (hud, motion) = (frame.hud, frame.motion);
    let slow = motion.slow_time();
    if slow > 0.0 {
        // Slowed time: the edges of the picture sink into ink.
        let full = [0.0, 0.0, c.width, c.height];
        c.shape(Shape::Vignette { strength: (slow * 1.3).min(1.0) }, full, INK, 0.8);
    }
    danger_edge(c, frame);
    let below = objective(c, tr, hud, motion);
    // On an ordinary day nobody hunts, hides or counts bells.
    let shown = c.master;
    let survival = shown * (1.0 - motion.everyday());
    c.master = survival;
    alert(c, tr, hud, frame);
    c.master = shown;
    danger_meters(c, tr, hud);
    toast(c, tr, motion);
    if hud.dialogue_active && hud.dialogue_text_key.is_some() {
        let top = dialogue(c, tr, frame, hits);
        if let Some(card) = motion.card() {
            tutorial_line(c, tr, &card, top);
        }
        return;
    }
    title_card(c, tr, motion);
    // Health stays visible while it matters, even by day.
    c.master = shown * (1.0 - motion.everyday() * (1.0 - motion.vitals_alpha()));
    status(c, tr, hud, motion);
    c.master = shown;
    counters(c, tr, hud);
    items(c, tr, motion);
    notebook(c, tr, motion);
    prompt(c, tr, motion);
    if let Some(card) = motion.card() {
        tutorial_card(c, tr, &card);
    } else if let Some((key, alpha)) = motion.hint() {
        hint_line(c, tr, below, key, alpha);
    }
}

/// A quiet nudge under the goal, for somebody who has been stuck for a while.
fn hint_line(c: &mut Canvas, tr: &Translator, top: f32, key: &str, alpha: f32) {
    let (size, line_height) = (22.0, 30.0);
    let lines = c.wrap(Story, size, 470.0, tr.tr(key));
    let width = lines.iter().map(|l| c.measure(Story, size, l)).fold(0.0, f32::max);
    let height = lines.len() as f32 * line_height;
    let x = MARGIN + 30.0;
    c.opacity = alpha;
    ink_strip(c, [MARGIN - 34.0, top, width + 108.0, height + 20.0], STRIP, 48.0);
    c.shape(Shape::Diamond, [MARGIN + 6.0, top + 19.0, 11.0, 11.0], ASH, 1.0);
    c.lines(Story, size, line_height, [x, top + 9.0], ASH, &lines);
    c.opacity = 1.0;
}

/// What the hero carries, bottom right. Comes up when something changes, then goes away.
fn items(c: &mut Canvas, tr: &Translator, motion: &HudMotion) {
    let Some(ItemStrip { items, alpha, news, freshness }) = motion.items() else {
        return;
    };
    if items.is_empty() {
        return;
    }
    const SLOT: f32 = 74.0;
    let total = items.len() as f32 * SLOT;
    let mut x = c.width - MARGIN - total;
    let y = c.height - 124.0;
    c.opacity = alpha;
    ink_strip(c, [x - 34.0, y - 34.0, total + 68.0, 68.0], 0.9, 49.0);
    for &(kind, count) in items {
        let fresh = if news == Some(kind) { freshness } else { 0.0 };
        let size = 40.0 + 10.0 * fresh * fresh;
        let center = [x + SLOT * 0.5 - if count > 1 { 9.0 } else { 0.0 }, y];
        item_icon(c, kind, center, size);
        if count > 1 {
            c.text(LabelBold, 19.0, center[0] + 24.0, y + 9.0, BONE, 1.0, &count.to_string());
        }
        if fresh > 0.0 {
            // The name of the new thing, once, above its picture.
            let name = tr.tr(item_key(kind));
            let width = c.measure(Story, 23.0, name);
            let left = (center[0] - width * 0.5).min(c.width - MARGIN - width);
            let shown = c.opacity;
            c.opacity = shown * (fresh * 3.0).min(1.0);
            ink_strip(c, [left - 34.0, y - 82.0, width + 68.0, 42.0], STRIP, 50.0);
            c.text(Story, 23.0, left, y - 61.0, BONE, 1.0, name);
            c.opacity = shown;
        }
        x += SLOT;
    }
    c.opacity = 1.0;
}

fn item_key(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Key => "ui.item.key",
        ItemKind::Fuse => "ui.item.fuse",
        ItemKind::OilCan => "ui.item.oil_can",
        ItemKind::Cloth => "ui.item.cloth",
        ItemKind::Bell => "ui.item.bell",
        ItemKind::Bandage => "ui.item.bandage",
    }
}

/// Small pictures put together from the overlay's own shapes, on a grid of 40 by 40.
fn item_icon(c: &mut Canvas, kind: ItemKind, [cx, cy]: [f32; 2], size: f32) {
    let s = size / 40.0;
    let mut part = |shape: Shape, [x, y, w, h]: [f32; 4], rgb: Rgb| {
        c.shape(shape, [cx + (x - 20.0) * s, cy + (y - 20.0) * s, w * s, h * s], rgb, 1.0);
    };
    let line = Shape::RoundOutline { radius: 3.0, stroke: 2.6 };
    match kind {
        ItemKind::Key => {
            part(Shape::Ring { stroke: 4.0, part: 1.0 }, [2.0, 12.0, 16.0, 16.0], BONE);
            part(Shape::Solid, [17.0, 18.0, 21.0, 4.0], BONE);
            part(Shape::Solid, [28.0, 21.0, 3.5, 7.0], BONE);
            part(Shape::Solid, [34.0, 21.0, 3.5, 9.0], BONE);
        }
        ItemKind::Fuse => {
            part(line, [9.0, 13.0, 22.0, 14.0], BONE);
            part(Shape::RoundBox { radius: 2.0 }, [2.0, 11.0, 9.0, 18.0], BONE);
            part(Shape::RoundBox { radius: 2.0 }, [29.0, 11.0, 9.0, 18.0], BONE);
            part(Shape::Solid, [11.0, 19.0, 18.0, 2.0], BONE);
        }
        ItemKind::OilCan => {
            part(Shape::Ring { stroke: 3.0, part: 1.0 }, [22.0, 13.0, 16.0, 16.0], BONE);
            part(Shape::RoundBox { radius: 3.0 }, [8.0, 15.0, 22.0, 22.0], BONE);
            part(Shape::Solid, [12.0, 4.0, 4.0, 12.0], BONE);
            part(Shape::Solid, [4.0, 4.0, 12.0, 4.0], BONE);
            part(Shape::Diamond, [14.0, 21.0, 10.0, 11.0], INK);
        }
        ItemKind::Cloth => {
            part(Shape::Paper { torn: 3.0, seed: 6.0 }, [4.0, 6.0, 32.0, 29.0], BONE);
            part(Shape::Solid, [9.0, 14.0, 22.0, 2.0], PAPER_FADED);
            part(Shape::Solid, [9.0, 26.0, 22.0, 2.0], PAPER_FADED);
            part(Shape::Solid, [25.0, 9.0, 2.0, 23.0], PAPER_FADED);
        }
        ItemKind::Bell => part(Shape::Bell { filled: true, stroke: 2.2 }, [2.0, 2.0, 36.0, 36.0], BONE),
        ItemKind::Bandage => {
            part(Shape::RoundBox { radius: 8.0 }, [2.0, 11.0, 36.0, 18.0], BONE);
            part(Shape::Solid, [13.0, 11.0, 2.0, 18.0], INK);
            part(Shape::Solid, [25.0, 11.0, 2.0, 18.0], INK);
            part(Shape::Solid, [18.5, 15.0, 3.0, 10.0], INK);
            part(Shape::Solid, [15.0, 18.5, 10.0, 3.0], INK);
        }
    }
}

/// A sheet of paper held up to the eyes, in letters large enough to read at once.
fn note_page(c: &mut Canvas, tr: &Translator, note: &NoteCard, alpha: f32) {
    let widest = (c.width - 200.0).min(1400.0);
    let mut width = 820.0_f32.min(widest);
    let mut pad = 64.0;
    // Long letters get smaller writing, and then a wider page, instead of running off it.
    let mut size = 31.0;
    let (title, body, height, inner) = loop {
        let inner = width - pad * 2.0;
        let title = c.wrap(StoryBold, 40.0, inner, tr.tr(&note.title_key));
        let body: Vec<Vec<String>> =
            note.body_keys.iter().map(|key| c.wrap(Story, size, inner, tr.tr(key))).collect();
        let rows: usize = body.iter().map(Vec::len).sum();
        let height = pad * 2.0
            + title.len() as f32 * 50.0
            + 30.0
            + rows as f32 * size * 1.4
            + body.len().saturating_sub(1) as f32 * size * 0.6;
        if height <= c.height - 135.0 || (size <= 22.0 && width >= widest) {
            break (title, body, height, inner);
        }
        if size > 22.0 {
            size -= 1.5;
        } else {
            pad = 48.0;
            width = (width + 80.0).min(widest);
        }
    };
    c.opacity = alpha;
    c.shape(Shape::Solid, [0.0, 0.0, c.width, c.height], INK, 0.62);
    let x = (c.width - width) * 0.5;
    let top = (c.height - 90.0 - height) * 0.5 + (1.0 - alpha) * 60.0;
    c.shape(Shape::Ink { fray: 12.0, rough: 8.0, seed: 51.0 }, [x + 12.0, top + 16.0, width, height], INK, 0.7);
    c.shape(Shape::Paper { torn: 9.0, seed: 8.0 }, [x, top, width, height], PAPER, 1.0);
    let mut y = top + pad;
    y += c.lines(StoryBold, 40.0, 50.0, [x + pad, y], PAPER_INK, &title) + 8.0;
    c.shape(Shape::Ink { fray: 60.0, rough: 0.0, seed: 52.0 }, [x + pad - 10.0, y, inner * 0.6, 2.5], PAPER_INK, 0.7);
    y += 22.0;
    for lines in &body {
        y += c.lines(Story, size, size * 1.4, [x + pad, y], PAPER_INK, lines) + size * 0.6;
    }
    let y = top + height + 48.0;
    let label = tr.tr("ui.note.close");
    let caps = key_cap_width(c, 21.0, "E") + 8.0 + key_cap_width(c, 21.0, "Esc") + 14.0;
    let total = caps + c.measure(Story, 25.0, label);
    let left = (c.width - total) * 0.5;
    ink_strip(c, [left - 50.0, y - 28.0, total + 100.0, 56.0], STRIP, 53.0);
    let first = key_cap(c, left, y, 21.0, "E") + 8.0;
    key_cap(c, left + first, y, 21.0, "Esc");
    c.text(Story, 25.0, left + caps, y, BONE, 1.0, label);
    c.opacity = 1.0;
}

/// F8: how long frames take, and how old the mouse motion in the picture is.
fn debug_line(c: &mut Canvas, tr: &Translator, r: &FrameReport) {
    let ms = |key: &str, value: f32| format!("{} {value:.1} ms", tr.tr(key));
    let lines = [
        format!("{} · {:.0} fps", ms("ui.debug.frame", r.frame_ms), r.fps),
        format!("{} {:.0} fps", tr.tr("ui.debug.low"), r.low_fps),
        ms("ui.debug.lag", r.lag_ms),
        ms("ui.debug.cpu", r.cpu_ms),
        ms("ui.debug.gpu", r.gpu_ms),
        ms("ui.debug.wait", r.wait_ms),
        format!("{} {}", tr.tr("ui.debug.missed"), r.late_frames),
    ];
    let size = 18.0;
    let width = lines.iter().map(|l| c.measure(Label, size, l)).fold(0.0, f32::max);
    let x = c.width - MARGIN - width;
    let y = c.height * 0.5 - 90.0;
    c.shape(Shape::RoundBox { radius: 6.0 }, [x - 16.0, y - 12.0, width + 32.0, 206.0], INK, 0.9);
    c.lines(Label, size, 26.0, [x, y], BONE, &lines);
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ---------------------------------------------------------------------------------------------
// Cinematic moments
// ---------------------------------------------------------------------------------------------

/// Height of one black bar: a cinema picture on a wide window, a thinner frame on others.
fn bar_height(c: &Canvas) -> f32 {
    ((c.height - c.width / 2.39) * 0.5).clamp(c.height * 0.1, c.height * 0.14)
}

fn letterbox(c: &mut Canvas, motion: &HudMotion) {
    let part = smooth(motion.letterbox());
    if part <= 0.0 {
        return;
    }
    let height = bar_height(c) * part;
    // Only the edge towards the picture is brushed; the others lie outside the window.
    for (seed, y) in [(41.0, -60.0), (42.0, c.height - height)] {
        let rect = [-90.0, y, c.width + 180.0, height + 60.0];
        c.shape(Shape::Ink { fray: 1.0, rough: 7.0, seed }, rect, [0.0; 3], 1.0);
    }
}

/// What is being said, at most two lines, inside the lower bar.
fn subtitle(c: &mut Canvas, tr: &Translator, motion: &HudMotion) {
    let Some((key, alpha)) = motion.subtitle() else {
        return;
    };
    let text = tr.tr(key);
    // Leaves room for the skip hint on the right, and the same on the left to stay centred.
    let in_bar = smooth(motion.letterbox());
    let in_play = (c.width - 1140.0).clamp(560.0, 1240.0);
    // While playing, the corners belong to health on the left and things on the right.
    let max_width = if in_bar > 0.5 { (c.width - 720.0).clamp(640.0, 1240.0) } else { in_play };
    let mut size = 33.0;
    let mut lines = c.wrap_balanced(Story, size, max_width, text);
    while lines.len() > 2 && size > 24.0 {
        size -= 1.5;
        lines = c.wrap_balanced(Story, size, max_width, text);
    }
    let line_height = size * 1.3;
    // A narrow window has no free middle at the bottom, so the line moves above the prompt.
    let low = if c.width > 1690.0 { 0.11 } else { 0.29 };
    let center_y = c.height - (c.height * low * (1.0 - in_bar) + bar_height(c) * 0.5 * in_bar);
    let height = lines.len() as f32 * line_height;
    let center = c.width * 0.5;
    c.opacity = alpha;
    let width = lines.iter().map(|l| c.measure(Story, size, l)).fold(0.0, f32::max);
    let strip = [center - width * 0.5 - 52.0, center_y - height * 0.5 - 12.0, width + 104.0, height + 24.0];
    ink_strip(c, strip, STRIP * (1.0 - in_bar), 43.0);
    for (i, line) in lines.iter().enumerate() {
        let y = center_y - height * 0.5 + (i as f32 + 0.5) * line_height;
        c.text_centered(Story, size, [center, y], BONE, 1.0, line);
    }
    c.opacity = 1.0;
}

/// Bottom right: the key to hold, and a ring that closes while it is held.
fn skip_hint(c: &mut Canvas, tr: &Translator, hud: &HudState, motion: &HudMotion) {
    let alpha = smooth(motion.letterbox());
    if alpha <= 0.0 {
        return;
    }
    let held = hud.skip_progress.clamp(0.0, 1.0);
    let (size, ring) = (19.0, 34.0);
    let label = tr.tr("ui.skip");
    let key = tr.tr("key.space");
    let y = c.height - bar_height(c) * 0.5;
    let total = key_cap_width(c, size, key) + 14.0 + c.measure(Label, size, label) + 16.0 + ring;
    let mut x = c.width - MARGIN - total;
    c.opacity = alpha;
    x += key_cap(c, x, y, size, key) + 14.0;
    let rgb = if held > 0.0 { BONE } else { ASH };
    x += c.text(Label, size, x, y, rgb, 1.0, label) + 16.0;
    let rect = [x, y - ring * 0.5, ring, ring];
    c.shape(Shape::Ring { stroke: 2.0, part: 1.0 }, rect, BONE, 0.35);
    if held > 0.0 {
        c.shape(Shape::Ring { stroke: 5.0, part: held }, rect, BONE, 1.0);
    }
    c.opacity = 1.0;
}

// ---------------------------------------------------------------------------------------------
// Tutorial
// ---------------------------------------------------------------------------------------------

/// One thing to press, drawn large.
enum Cap<'a> {
    Key(&'a str),
    /// 0 move, 1 left button, 2 right button.
    Mouse(u8),
    /// W above A, S and D, the way they lie on the keyboard.
    Walk,
}

/// Turns `key.*` names into drawings. Four separate walking keys become one cluster.
fn caps<'a>(tr: &Translator<'a>, keys: &'a [String]) -> Vec<Cap<'a>> {
    const WALK: [&str; 4] = ["key.w", "key.a", "key.s", "key.d"];
    let cluster = WALK.iter().all(|w| keys.iter().any(|k| k == w));
    let mut out = Vec::new();
    for key in keys {
        let walking = key == "key.wasd" || (cluster && WALK.contains(&key.as_str()));
        match key.as_str() {
            _ if walking => {
                if !out.iter().any(|cap| matches!(cap, Cap::Walk)) {
                    out.push(Cap::Walk);
                }
            }
            "key.mouse" | "key.mouse_move" => out.push(Cap::Mouse(0)),
            "key.mouse_left" | "key.lmb" => out.push(Cap::Mouse(1)),
            "key.mouse_right" | "key.rmb" => out.push(Cap::Mouse(2)),
            _ => out.push(Cap::Key(tr.tr(key))),
        }
    }
    out
}

const BIG_CAP: f32 = 56.0;
const CAP_GAP: f32 = 12.0;

/// A key as it looks on a desk: a pale face standing on a darker foot. Returns its width.
fn big_key(c: &mut Canvas, x: f32, y: f32, label: &str) -> f32 {
    let size = 27.0;
    let width = (c.measure(LabelBold, size, label) + 34.0).max(BIG_CAP);
    let shape = Shape::RoundBox { radius: 10.0 };
    c.shape(shape, [x, y + 6.0, width, BIG_CAP], [0.45, 0.43, 0.39], 1.0);
    c.shape(shape, [x, y, width, BIG_CAP], BONE, 1.0);
    c.text_centered(LabelBold, size, [x + width * 0.5, y + BIG_CAP * 0.5], INK, 1.0, label);
    width
}

/// Draws a cap with its top at `y`, centred in a row of height `row`. Returns its width.
fn big_cap(c: &mut Canvas, x: f32, y: f32, row: f32, cap: &Cap) -> f32 {
    match cap {
        Cap::Key(label) => big_key(c, x, y + (row - BIG_CAP - 6.0) * 0.5, label),
        Cap::Mouse(button) => {
            let (w, h) = (44.0, 64.0);
            let top = y + (row - h) * 0.5;
            let side = if *button == 0 { 30.0 } else { 0.0 };
            c.shape(Shape::Mouse { button: *button, stroke: 3.4 }, [x + side, top, w, h], BONE, 1.0);
            if *button == 0 {
                for (mark, at) in [("‹", x + 4.0), ("›", x + side + w + 14.0)] {
                    c.text(LabelBold, 38.0, at, top + h * 0.5 - 4.0, BONE, 1.0, mark);
                }
            }
            w + side * 2.0
        }
        Cap::Walk => {
            let step = BIG_CAP + 8.0;
            big_key(c, x + step, y, "W");
            for (i, key) in ["A", "S", "D"].into_iter().enumerate() {
                big_key(c, x + i as f32 * step, y + step + 4.0, key);
            }
            step * 3.0 - 8.0
        }
    }
}

/// The lesson card, on the left between the goal and the player's own state. The middle of the
/// picture stays free, because that is where the danger is.
fn tutorial_card(c: &mut Canvas, tr: &Translator, view: &CardView) {
    let card = view.card;
    let width = 430.0;
    let caps = caps(tr, &card.key_cap_keys);
    let row = match caps.iter().any(|cap| matches!(cap, Cap::Walk)) {
        _ if caps.is_empty() => 0.0,
        true => 130.0,
        false => 68.0,
    };
    let title = c.wrap(StoryBold, 34.0, width, tr.tr(&card.title_key));
    let body = c.wrap(Story, 25.0, width, tr.tr(&card.body_key));
    let title_height = title.len() as f32 * 42.0;
    let row_height = if row > 0.0 { row + 38.0 } else { 14.0 };
    let height = title_height + row_height + body.len() as f32 * 34.0 + 34.0;

    let x = MARGIN + 6.0 - (1.0 - view.enter) * 70.0;
    let top = (c.height * 0.47 - height * 0.5).max(236.0);
    c.opacity = view.alpha;
    ink_strip(c, [x - 40.0, top - 26.0, width + 96.0, height + 44.0], 0.95, 44.0);
    c.lines(StoryBold, 34.0, 42.0, [x, top], BONE, &title);

    let mut y = top + title_height;
    if row > 0.0 {
        y += 18.0;
        // The keys step back once they have been pressed, and the check mark takes their place.
        let held = c.opacity;
        c.opacity = held * (1.0 - 0.65 * view.done);
        let mut cap_x = x;
        for cap in &caps {
            cap_x += big_cap(c, cap_x, y, row, cap) + CAP_GAP;
        }
        c.opacity = held;
    }
    if view.done > 0.0 {
        // Lands slightly too large and settles, like a stamp.
        let size = 96.0 * (1.25 - 0.25 * view.done);
        let center = [x + width - 62.0, y + row.max(40.0) * 0.5];
        let rect = [center[0] - size * 0.5, center[1] - size * 0.5, size, size];
        c.shape(Shape::Check { brush: 17.0, part: view.done }, rect, BONE, 1.0);
    }
    y = top + title_height + row_height;
    y += c.lines(Story, 25.0, 34.0, [x, y], BONE, &body) + 16.0;
    progress_stroke(c, [x, y, width], view.progress);
    c.opacity = 1.0;
}

/// A faint pencil line that is gone over in ink as the player does what the card asks.
fn progress_stroke(c: &mut Canvas, [x, y, width]: [f32; 3], progress: f32) {
    c.shape(Shape::Solid, [x, y + 3.0, width, 2.0], BONE, 0.3);
    if progress > 0.0 {
        let rect = [x - 4.0, y, (width + 8.0) * progress, 8.0];
        c.shape(Shape::Ink { fray: 10.0, rough: 2.0, seed: 45.0 }, rect, BONE, 1.0);
    }
}

/// While somebody is talking, the lesson shrinks to one line above the dialogue.
fn tutorial_line(c: &mut Canvas, tr: &Translator, view: &CardView, dialogue_top: f32) {
    let size = 23.0;
    let caps = caps(tr, &view.card.key_cap_keys);
    let cap_width = |c: &Canvas, cap: &Cap| match cap {
        Cap::Key(label) => key_cap_width(c, 20.0, label),
        Cap::Mouse(_) => 26.0,
        Cap::Walk => key_cap_width(c, 20.0, "WASD"),
    };
    let caps_width: f32 = caps.iter().map(|cap| cap_width(c, cap) + 8.0).sum();
    let max_width = (c.width - 260.0).min(1100.0) - caps_width;
    let body = c.wrap_balanced(Story, size, max_width, tr.tr(&view.card.body_key));
    let text_width = body.iter().map(|l| c.measure(Story, size, l)).fold(0.0, f32::max);
    let total = caps_width + 10.0 + text_width;
    let height = (body.len() as f32 * 31.0).max(42.0);
    let mut x = c.width * 0.5 - total * 0.5;
    let y = dialogue_top - 26.0 - height * 0.5 + (1.0 - view.enter) * 16.0;
    c.opacity = view.alpha;
    ink_strip(c, [x - 50.0, y - height * 0.5 - 8.0, total + 100.0, height + 16.0], STRIP, 46.0);
    for cap in &caps {
        match cap {
            Cap::Key(label) => _ = key_cap(c, x, y, 20.0, label),
            Cap::Mouse(button) => {
                let rect = [x, y - 19.0, 26.0, 38.0];
                c.shape(Shape::Mouse { button: *button, stroke: 2.4 }, rect, BONE, 1.0);
            }
            Cap::Walk => _ = key_cap(c, x, y, 20.0, "WASD"),
        }
        x += cap_width(c, cap) + 8.0;
    }
    c.lines(Story, size, 31.0, [x + 10.0, y - body.len() as f32 * 15.5], BONE, &body);
    if view.done > 0.0 {
        let rect = [x + 10.0 + text_width - 6.0, y - 34.0, 58.0, 58.0];
        c.shape(Shape::Check { brush: 11.0, part: view.done }, rect, BONE, 1.0);
    }
    c.opacity = 1.0;
}

// ---------------------------------------------------------------------------------------------
// Widgets
// ---------------------------------------------------------------------------------------------

fn danger_edge(c: &mut Canvas, frame: &OverlayFrame) {
    let health = frame.hud.health_ratio.clamp(0.0, 1.0);
    let mut strength = frame.motion.damage() * if frame.reduced_flash { 0.35 } else { 0.85 };
    if health < LOW_HEALTH {
        let worry = (1.0 - health / LOW_HEALTH) * 0.35 + 0.12;
        // One slow breath every two seconds, or steady with reduced flash.
        let breath = if frame.reduced_flash {
            1.0
        } else {
            0.85 + 0.15 * (frame.time_secs * std::f32::consts::PI).sin()
        };
        strength = strength.max(worry * breath);
    }
    if strength > 0.01 {
        let full = [0.0, 0.0, c.width, c.height];
        c.shape(Shape::Vignette { strength: strength.min(1.0) }, full, EMBER, 0.6);
    }
}

/// Returns where the next thing may be drawn below it.
fn objective(c: &mut Canvas, tr: &Translator, hud: &HudState, motion: &HudMotion) -> f32 {
    let Some(key) = &hud.objective_key else {
        return 30.0;
    };
    let (size, line_height, y) = (25.0, 34.0, 38.0);
    let lines = c.wrap(Story, size, 500.0, tr.tr(key));
    let width = lines.iter().map(|l| c.measure(Story, size, l)).fold(150.0, f32::max);
    let text_height = 38.0 + lines.len() as f32 * line_height;
    let height = text_height + if hud.objective_bearing.is_some() { 30.0 } else { 0.0 };
    ink_strip(c, [MARGIN - 34.0, y - 12.0, width + 84.0, height + 24.0], STRIP, 3.0);
    let fresh = motion.objective_emphasis();
    c.shape(Shape::Solid, [MARGIN - 14.0, y + 4.0, 3.0 + 3.0 * fresh, height - 8.0], BONE, 0.45 + 0.55 * fresh);
    c.text(LabelBold, 17.0, MARGIN + 6.0, y + 13.0, ASH, 1.0, tr.tr("ui.hud.objective"));
    c.lines(Story, size, line_height, [MARGIN + 6.0, y + 32.0], BONE, &lines);
    if let Some([turn, metres]) = hud.objective_bearing {
        goal_compass(c, tr, [MARGIN + 6.0, y + text_height + 10.0], turn, metres);
    }
    y + height + 18.0
}

/// A short line that shows which way to turn: the mark sits in the middle when the goal is ahead
/// and becomes hollow at the edge when it is behind the player.
fn goal_compass(c: &mut Canvas, tr: &Translator, at: [f32; 2], turn: f32, metres: f32) {
    const HALF: f32 = 70.0;
    let [x, y] = at;
    let side = turn / std::f32::consts::FRAC_PI_2;
    let behind = side.abs() > 1.0;
    let mark = x + HALF + side.clamp(-1.0, 1.0) * HALF;
    c.shape(Shape::Solid, [x, y - 1.0, HALF * 2.0, 2.0], BONE, 0.35);
    c.shape(Shape::Solid, [x + HALF - 1.0, y - 6.0, 2.0, 12.0], BONE, 0.5);
    c.shape(Shape::Solid, [mark - 5.0, y - 9.0, 10.0, 18.0], BONE, 1.0);
    if behind {
        c.shape(Shape::Solid, [mark - 3.0, y - 7.0, 6.0, 14.0], INK, 1.0);
    }
    let label = format!("{metres:.0} {}", tr.tr("ui.hud.metres"));
    c.text(LabelBold, 17.0, x + HALF * 2.0 + 16.0, y + 6.0, ASH, 1.0, &label);
}

/// What the nearest threat is doing: eyelid position, wording and marks all change, not only colour.
fn alert(c: &mut Canvas, tr: &Translator, hud: &HudState, frame: &OverlayFrame) {
    let center = c.width * 0.5;
    let y = 58.0;
    let (key, open, crossed, rgb, mark) = match hud.alert_state {
        AlertState::Calm | AlertState::Dead => {
            // Quiet closed eye: nobody is looking.
            c.shape(Shape::Ink { fray: 16.0, rough: 3.0, seed: 9.0 }, [center - 44.0, y - 20.0, 88.0, 40.0], INK, 0.55);
            c.shape(Shape::Eye { open: 0.0, stroke: 3.0, crossed: false }, [center - 22.0, y - 14.0, 44.0, 28.0], BONE, 0.7);
            return;
        }
        AlertState::Suspicious => ("alert.suspicious", 0.45, false, BONE, "?"),
        AlertState::Searching => ("alert.searching", 0.75, false, BONE, "?"),
        AlertState::Chasing => ("alert.chasing", 1.0, false, EMBER_TEXT, "!"),
        AlertState::Staggered => ("alert.staggered", 0.6, true, BONE, ""),
    };
    let label = tr.tr(key).to_uppercase();
    let size = 22.0;
    let eye = 58.0;
    let label_width = c.measure(LabelBold, size, &label);
    let mark_width = if mark.is_empty() { 0.0 } else { 22.0 };
    let total = eye + 14.0 + label_width + mark_width;
    let x = center - total * 0.5;
    ink_strip(c, [x - 46.0, y - 30.0, total + 92.0, 60.0], STRIP, 9.0);
    // While searching, the eye looks from side to side.
    let sway = if hud.alert_state == AlertState::Searching {
        (frame.time_secs * 2.2).sin() * 4.0
    } else {
        0.0
    };
    c.shape(Shape::Eye { open, stroke: 3.2, crossed }, [x + sway, y - 19.0, eye, 38.0], rgb, 1.0);
    c.text(LabelBold, size, x + eye + 14.0, y, rgb, 1.0, &label);
    if !mark.is_empty() {
        c.text(StoryBold, 32.0, x + eye + 14.0 + label_width + 9.0, y, rgb, 1.0, mark);
    }
    if hud.alert_state == AlertState::Chasing {
        for side in [-1.0, 1.0] {
            let bar_x = center + side * (total * 0.5 + 60.0) - 28.0;
            c.shape(Shape::Ink { fray: 18.0, rough: 1.0, seed: 2.0 + side }, [bar_x, y - 3.0, 56.0, 6.0], EMBER, 0.95);
        }
    }
}

/// Contagion and Rift growth, top right, shown only while they matter.
fn danger_meters(c: &mut Canvas, tr: &Translator, hud: &HudState) {
    let mut y = 50.0;
    let width = 220.0;
    let x = c.width - MARGIN - width;
    let contagion_rgb = if hud.contagion_intensity > 0.5 { EMBER } else { ASH };
    for (key, value, rgb, seed) in [
        ("ui.hud.contagion", hud.contagion_intensity, contagion_rgb, 5.0),
        ("ui.hud.rift", hud.rift_escalation, EMBER, 6.0),
    ] {
        if value <= 0.01 {
            continue;
        }
        ink_strip(c, [x - 34.0, y - 18.0, width + 60.0, 58.0], STRIP, seed);
        c.text(Label, 18.0, x, y, BONE, 1.0, tr.tr(key));
        let percent = format!("{:.0}%", value.clamp(0.0, 1.0) * 100.0);
        let percent_width = c.measure(LabelBold, 18.0, &percent);
        c.text(LabelBold, 18.0, x + width - percent_width, y, BONE, 1.0, &percent);
        bar(c, [x, y + 18.0, width, 6.0], value, rgb);
        y += 66.0;
    }
}

/// Lantern, bells, cover, and (while they matter) health and stamina, bottom left.
fn status(c: &mut Canvas, tr: &Translator, hud: &HudState, motion: &HudMotion) {
    let x = MARGIN;
    let y = c.height - 66.0;
    let vitals = motion.vitals_alpha();
    let raised = 64.0 * vitals;
    let row = y + 14.0 - raised;

    let hidden = hud.hidden_factor.clamp(0.0, 1.0);
    let cover = if hidden > 0.6 { "ui.hud.hidden" } else { "ui.hud.exposed" };
    let cover_label = tr.tr(cover);
    let cover_width = c.measure(Label, 18.0, cover_label);
    let row_width = 246.0 + cover_width;
    ink_strip(c, [x - 34.0, row - 27.0, row_width + 74.0, 54.0], 0.88, 1.0);

    c.shape(Shape::Lantern { lit: hud.lantern_lit, stroke: 2.4 }, [x, row - 17.0, 28.0, 34.0], BONE, if hud.lantern_lit { 1.0 } else { 0.75 });
    let bells = hud.bells_remaining;
    let bell_alpha = if bells > 0 { 1.0 } else { 0.6 };
    c.shape(Shape::Bell { filled: bells > 0, stroke: 2.2 }, [x + 52.0, row - 16.0, 32.0, 32.0], BONE, bell_alpha);
    c.text(LabelBold, 20.0, x + 90.0, row, BONE, 1.0, &bells.to_string());

    // Cover: four strokes that fill up, then a word.
    for i in 0..4 {
        let filled = hidden * 4.0 - i as f32 >= 0.5;
        let pip = [x + 136.0 + i as f32 * 22.0, row - 9.0, 14.0, 18.0];
        if filled {
            c.shape(Shape::RoundBox { radius: 2.0 }, pip, BONE, 1.0);
        } else {
            c.shape(Shape::RoundOutline { radius: 2.0, stroke: 1.8 }, pip, BONE, 0.6);
        }
    }
    c.text(Label, 18.0, x + 236.0, row, BONE, 1.0, cover_label);

    if vitals <= 0.01 {
        return;
    }
    c.opacity = vitals;
    let health = hud.health_ratio.clamp(0.0, 1.0);
    let low = health < LOW_HEALTH;
    let label_x = x + 292.0;
    ink_strip(c, [x - 34.0, y - 22.0, 480.0, 70.0], 0.88, 2.0);
    let health_height = if low { 11.0 } else { 8.0 };
    bar(c, [x, y - health_height * 0.5, 276.0, health_height], health, if low { EMBER } else { BONE });
    let health_label = tr.tr(if low { "ui.hud.health_low" } else { "ui.hud.health" });
    c.text(if low { LabelBold } else { Label }, 17.0, label_x, y, BONE, 1.0, health_label);
    bar(c, [x, y + 25.0, 276.0, 5.0], hud.stamina_ratio, ASH);
    c.text(Label, 17.0, label_x, y + 27.0, BONE, 1.0, tr.tr("hud.stamina"));
    c.opacity = 1.0;
}

/// Things gathered so far, bottom right. Nothing is shown until there is something to count.
fn counters(c: &mut Canvas, tr: &Translator, hud: &HudState) {
    let entries: Vec<String> = [
        ("ui.hud.cores", hud.cores_absorbed),
        ("ui.hud.remnants", hud.remnants_collected),
        ("ui.hud.notes", hud.observed_kinds),
    ]
    .into_iter()
    .filter(|(_, count)| *count > 0)
    .map(|(key, count)| format!("{}  {count}", tr.tr(key)))
    .collect();
    if entries.is_empty() {
        return;
    }
    let size = 18.0;
    let y = c.height - 52.0;
    let gap = 34.0;
    let widths: Vec<f32> = entries.iter().map(|e| c.measure(Label, size, e)).collect();
    let total = widths.iter().sum::<f32>() + gap * (entries.len() - 1) as f32;
    let mut x = c.width - MARGIN - total;
    ink_strip(c, [x - 36.0, y - 24.0, total + 72.0, 48.0], 0.88, 4.0);
    for (i, (entry, width)) in entries.iter().zip(&widths).enumerate() {
        if i > 0 {
            c.shape(Shape::Diamond, [x - gap * 0.5 - 4.0, y - 4.0, 8.0, 8.0], ASH, 0.9);
        }
        c.text(Label, size, x, y, BONE, 1.0, entry);
        x += width + gap;
    }
}

fn prompt(c: &mut Canvas, tr: &Translator, motion: &HudMotion) {
    let Some((key, alpha)) = motion.prompt() else {
        return;
    };
    c.opacity = alpha;
    let y = c.height * 0.80;
    prompt_row(c, y, tr.tr(key), 27.0);
    c.opacity = 1.0;
}

/// One centred line: key cap, then what it does.
fn prompt_row(c: &mut Canvas, y: f32, text: &str, size: f32) {
    let hint = split_key_hint(text);
    let cap_size = size * 0.84;
    let label_width = c.measure(Story, size, hint.label);
    let (qualifier_width, cap_width) = if hint.key.is_empty() {
        (0.0, 0.0)
    } else {
        let q = c.measure(Label, cap_size, hint.qualifier);
        (if q > 0.0 { q + 10.0 } else { 0.0 }, key_cap_width(c, cap_size, hint.key) + 16.0)
    };
    let total = qualifier_width + cap_width + label_width;
    let mut x = c.width * 0.5 - total * 0.5;
    ink_strip(c, [x - 52.0, y - size * 1.15, total + 104.0, size * 2.3], STRIP, 7.0);
    if !hint.key.is_empty() {
        c.text(Label, cap_size, x, y, BONE, 1.0, hint.qualifier);
        x += qualifier_width;
        key_cap(c, x, y, cap_size, hint.key);
        x += cap_width;
    }
    c.text(Story, size, x, y, BONE, 1.0, hint.label);
}

fn toast(c: &mut Canvas, tr: &Translator, motion: &HudMotion) {
    let Some(key) = motion.toast_key() else {
        return;
    };
    let text = tr.tr(key);
    let alpha = motion.toast_alpha(text.chars().count());
    if alpha <= 0.0 {
        return;
    }
    c.opacity = alpha;
    let size = 24.0;
    let lines = c.wrap_balanced(Story, size, 640.0, text);
    let width = lines.iter().map(|l| c.measure(Story, size, l)).fold(0.0, f32::max);
    let height = lines.len() as f32 * 32.0;
    let top = 112.0;
    let center = c.width * 0.5;
    ink_strip(c, [center - width * 0.5 - 48.0, top - 9.0, width + 96.0, height + 18.0], STRIP, 8.0);
    for (i, line) in lines.iter().enumerate() {
        c.text_centered(Story, size, [center, top + 16.0 + i as f32 * 32.0], BONE, 1.0, line);
    }
    c.opacity = 1.0;
}

fn title_card(c: &mut Canvas, tr: &Translator, motion: &HudMotion) {
    let Some((key, alpha, drawn)) = motion.title_card() else {
        return;
    };
    c.opacity = alpha;
    let text = tr.tr(key);
    let size = 58.0;
    let center = [c.width * 0.5, c.height * 0.34];
    let width = c.measure(Story, size, text);
    ink_strip(c, [center[0] - width * 0.5 - 130.0, center[1] - 76.0, width + 260.0, 152.0], STRIP, 11.0);
    c.text_centered(Story, size, center, BONE, 1.0, text);
    let rule = (width + 60.0) * drawn;
    for y in [center[1] - 52.0, center[1] + 52.0] {
        c.shape(Shape::Ink { fray: 40.0, rough: 0.0, seed: y }, [center[0] - rule * 0.5, y - 1.0, rule, 2.5], BONE, 0.8);
    }
    c.opacity = 1.0;
}

const NOTEBOOK_SECTIONS: [(&str, &str); 3] = [
    (".senses", "ui.notebook.senses"),
    (".habits", "ui.notebook.habits"),
    (".weakness", "ui.notebook.weakness"),
];

/// Paper page that fills in while the player watches a monster.
fn notebook(c: &mut Canvas, tr: &Translator, motion: &HudMotion) {
    let Some((page, alpha)) = motion.notebook() else {
        return;
    };
    let (width, pad, size, line_height) = (450.0, 34.0, 22.0, 31.0);
    let inner = width - pad * 2.0;

    // Known kinds of entry keep a fixed place so unread ones can show as scribbles.
    let is_known = |key: &str| NOTEBOOK_SECTIONS.iter().any(|(suffix, _)| key.ends_with(suffix));
    let mut sections: Vec<(Option<&str>, Option<Vec<String>>)> = NOTEBOOK_SECTIONS
        .iter()
        .map(|(suffix, heading)| {
            let line = page.line_keys.iter().find(|k| k.ends_with(suffix));
            (Some(tr.tr(heading)), line.map(|k| c.wrap(Story, size, inner, tr.tr(k))))
        })
        .collect();
    for key in page.line_keys.iter().filter(|k| !is_known(k)) {
        sections.push((None, Some(c.wrap(Story, size, inner, tr.tr(key)))));
    }
    let title = c.wrap(StoryBold, 32.0, inner - 60.0, tr.tr(&page.title_key));
    let title_height = title.len() as f32 * 40.0;
    let body: f32 = sections
        .iter()
        .map(|(heading, lines)| {
            let text = lines.as_ref().map_or(line_height, |l| l.len() as f32 * line_height);
            text + 14.0 + if heading.is_some() { 26.0 } else { 0.0 }
        })
        .sum();
    let height = pad * 2.0 + title_height + 48.0 + body;

    c.opacity = alpha;
    let x = c.width - MARGIN - width + (1.0 - alpha) * 40.0;
    let mut y = (c.height * 0.5 - height * 0.5).max(190.0);
    c.shape(Shape::Ink { fray: 10.0, rough: 6.0, seed: 13.0 }, [x + 8.0, y + 12.0, width, height], INK, 0.55);
    c.shape(Shape::Paper { torn: 7.0, seed: 3.0 }, [x, y, width, height], PAPER, 0.98);

    let left = x + pad;
    y += pad;
    c.lines(StoryBold, 32.0, 40.0, [left, y], PAPER_INK, &title);
    // How much of the page is written, as a ring drawn shut by the pen.
    let progress = page.progress.clamp(0.0, 1.0);
    let ring = [x + width - pad - 40.0, y, 40.0, 40.0];
    c.shape(Shape::Ring { stroke: 2.0, part: 1.0 }, ring, PAPER_FADED, 0.45);
    c.shape(Shape::Ring { stroke: 5.0, part: progress }, ring, PAPER_INK, 1.0);
    y += title_height + 6.0;
    c.shape(Shape::Solid, [left, y, inner, 1.5], PAPER_INK, 0.55);
    let status = if progress >= 1.0 { "ui.notebook.done" } else { "ui.notebook.observing" };
    c.text(Label, 17.0, left, y + 17.0, PAPER_FADED, 1.0, tr.tr(status));
    y += 46.0;

    for (i, (heading, lines)) in sections.iter().enumerate() {
        if let Some(heading) = heading {
            c.text(LabelBold, 17.0, left, y + 13.0, PAPER_FADED, 1.0, heading);
            y += 26.0;
        }
        match lines {
            Some(lines) => y += c.lines(Story, size, line_height, [left, y], PAPER_INK, lines),
            None => {
                let w = inner * [0.86, 0.72, 0.9][i % 3];
                c.shape(Shape::Scribble { stroke: 2.0, seed: i as f32 * 2.1 }, [left, y + 5.0, w, 20.0], PAPER_FADED, 0.75);
                y += line_height;
            }
        }
        y += 14.0;
    }
    c.opacity = 1.0;
}

/// Returns the height at which the panel begins, so other things can sit above it.
fn dialogue(c: &mut Canvas, tr: &Translator, frame: &OverlayFrame, hits: &mut Vec<MenuHit>) -> f32 {
    let (hud, motion) = (frame.hud, frame.motion);
    let Some(text_key) = &hud.dialogue_text_key else {
        return c.height;
    };
    let width = (c.width - 200.0).min(1160.0);
    let (pad, size, line_height) = (52.0, 28.0, 40.0);
    let (option_size, option_height, indent) = (25.0, 35.0, 52.0);
    let inner = width - pad * 2.0;
    let text = c.wrap(Story, size, inner, tr.tr(text_key));
    let options: Vec<Vec<String>> = hud
        .dialogue_option_keys
        .iter()
        .map(|k| c.wrap(Story, option_size, inner - indent, tr.tr(k)))
        .collect();
    let speaker = hud.dialogue_speaker_key.as_deref().map(|k| tr.tr(k));

    let speaker_height = if speaker.is_some() { 50.0 } else { 0.0 };
    let text_height = text.len() as f32 * line_height;
    let options_height: f32 = options.iter().map(|o| o.len() as f32 * option_height + 12.0).sum();
    let gap = if options.is_empty() { 0.0 } else { 26.0 };
    let height = 64.0 + speaker_height + text_height + gap + options_height;
    let x = c.width * 0.5 - width * 0.5;
    let top = c.height - 40.0 - height;

    c.shape(Shape::Ink { fray: 26.0, rough: 12.0, seed: 17.0 }, [x, top, width, height], INK, 0.95);
    c.opacity = motion.dialogue_alpha();
    let left = x + pad;
    let mut y = top + 32.0;
    if let Some(speaker) = speaker {
        let w = c.text(StoryBold, 27.0, left, y + 15.0, BONE, 1.0, speaker);
        c.shape(Shape::Ink { fray: 30.0, rough: 0.0, seed: 4.0 }, [left - 8.0, y + 35.0, w + 60.0, 2.5], BONE, 0.7);
        y += speaker_height;
    }
    y += c.lines(Story, size, line_height, [left, y], BONE, &text) + gap;
    for (i, option) in options.iter().enumerate() {
        // E answers too when there is nothing to choose between.
        let key = if options.len() == 1 { "E".into() } else { (i + 1).to_string() };
        let row = option.len() as f32 * option_height + 8.0;
        let area = [left - 20.0, y - 4.0, inner + 40.0, row];
        let hit = MenuHit { click: Click::Reply(i as u8 + 1), rect: c.to_px(area) };
        if options.len() > 1 && frame.live.cursor.is_some_and(|at| hit.contains(at)) {
            c.shape(Shape::Ink { fray: 50.0, rough: 5.0, seed: 54.0 }, area, BONE, 0.12);
        }
        hits.push(hit);
        key_cap(c, left, y + option_height * 0.5, 21.0, &key);
        y += c.lines(Story, option_size, option_height, [left + indent, y], BONE, option) + 12.0;
    }
    c.opacity = 1.0;
    top
}

fn notice_line(c: &mut Canvas, tr: &Translator, notice: &Notice) {
    let text = &format!("{}: {}", tr.tr(notice.key), on_off(tr, notice.on));
    c.opacity = notice.alpha;
    let size = 19.0;
    let width = c.measure(Label, size, text);
    let y = c.height - 110.0;
    let x = c.width - MARGIN - width;
    ink_strip(c, [x - 36.0, y - 24.0, width + 66.0, 48.0], STRIP, 12.0);
    c.text(Label, size, x, y, BONE, 1.0, text);
    c.opacity = 1.0;
}

// ---------------------------------------------------------------------------------------------
// Full screens
// ---------------------------------------------------------------------------------------------

const CONTROLS: [(&[&str], &str); 12] = [
    (&["W", "A", "S", "D"], "ui.control.move"),
    (&["ui.key.mouse"], "ui.control.look"),
    (&["Shift"], "ui.control.sprint"),
    (&["Ctrl"], "ui.control.crouch"),
    (&["Q"], "ui.control.observe"),
    (&["E"], "ui.control.interact"),
    (&["F"], "ui.control.bell"),
    (&["L"], "ui.control.lantern"),
    (&["ui.key.lmb", "ui.key.space"], "ui.control.strike"),
    (&["1", "–", "4"], "ui.control.reply"),
    (&["R"], "ui.control.restart"),
    (&["Esc"], "ui.control.pause"),
];

/// Two-column list of keys. Returns its height.
fn controls(c: &mut Canvas, tr: &Translator, x: f32, top: f32, columns: usize, column_width: f32) -> f32 {
    let (cap, label, row) = (17.0, 21.0, 43.0);
    let rows = CONTROLS.len().div_ceil(columns);
    for (i, (keys, action)) in CONTROLS.iter().enumerate() {
        let column = i / rows;
        let y = top + (i % rows) as f32 * row + row * 0.5;
        let mut key_x = x + column as f32 * column_width;
        for key in *keys {
            if *key == "–" {
                key_x += c.text(Label, cap, key_x, y, BONE, 1.0, key) + 5.0;
            } else {
                key_x += key_cap(c, key_x, y, cap, tr.tr(key)) + 5.0;
            }
        }
        c.text(Story, label, x + column as f32 * column_width + 166.0, y, BONE, 1.0, tr.tr(action));
    }
    rows as f32 * row
}

fn start_screen(
    c: &mut Canvas,
    tr: &Translator,
    frame: &OverlayFrame,
    level_title_key: &str,
    hits: &mut Vec<MenuHit>,
) {
    let (w, h) = (c.width, c.height);
    c.shape(Shape::Solid, [0.0, 0.0, w, h], INK, 0.35);
    c.shape(Shape::FadeRight { solid: 0.62 }, [0.0, 0.0, w * 0.92, h], INK, 0.93);

    let x = 120.0;
    let mut y = h * 0.5 - 318.0;
    c.text(Story, 112.0, x - 5.0, y, BONE, 1.0, tr.tr("game.title"));
    y += 92.0;
    c.shape(Shape::Ink { fray: 160.0, rough: 0.0, seed: 21.0 }, [x - 60.0, y - 6.0, 760.0, 3.0], BONE, 0.8);
    y += 34.0;
    c.text(Label, 23.0, x, y, ASH, 1.0, tr.tr(level_title_key));
    y += 50.0;
    c.text(Story, 31.0, x, y, BONE, 1.0, tr.tr("ui.start.motto"));
    y += 62.0;
    y += controls(c, tr, x, y, 2, 470.0);
    y += 78.0;

    // A slow breath, well under one per second.
    let breath = if frame.reduced_flash { 1.0 } else { 0.86 + 0.14 * (frame.time_secs * 2.0).cos() };
    let begin = tr.tr("ui.start.begin");
    c.shape(Shape::Diamond, [x, y - 8.0, 16.0, 16.0], BONE, breath);
    c.text(Story, 38.0, x + 34.0, y, BONE, breath, begin);
    y += 64.0;

    let other = match tr.locale {
        Locale::En => "Українська",
        Locale::Uk => "English",
    };
    let cap = key_cap(c, x, y, 17.0, "F4");
    let label = c.text(Label, 20.0, x + cap + 12.0, y, BONE, 1.0, other);
    hits.push(MenuHit {
        click: Click::Menu { item: MenuItem::Language, step: 1 },
        rect: c.to_px([x - 10.0, y - 24.0, cap + label + 32.0, 48.0]),
    });
    let x = x + cap + label + 62.0;
    let cap = key_cap(c, x, y, 17.0, "Esc");
    let label = c.text(Label, 20.0, x + cap + 12.0, y, BONE, 1.0, tr.tr("ui.pause.quit"));
    hits.push(MenuHit {
        click: Click::Menu { item: MenuItem::Quit, step: 1 },
        rect: c.to_px([x - 10.0, y - 24.0, cap + label + 32.0, 48.0]),
    });
}

fn on_off<'k>(tr: &Translator<'k>, on: bool) -> &'k str {
    tr.tr(if on { "ui.on" } else { "ui.off" })
}

fn setting_value(tr: &Translator, item: MenuItem, settings: &MenuSettings) -> String {
    match item {
        MenuItem::Language => match tr.locale {
            Locale::En => "English".into(),
            Locale::Uk => "Українська".into(),
        },
        MenuItem::EffectsVolume => format!("{}%", settings.effects_volume.min(10) as u32 * 10),
        MenuItem::MusicVolume => format!("{}%", settings.music_volume.min(10) as u32 * 10),
        MenuItem::MouseSpeed => format!("{}%", settings.mouse_speed as u32 * 10),
        MenuItem::ReducedFlash => on_off(tr, settings.reduced_flash).to_owned(),
        MenuItem::CameraMotion => format!("{}%", settings.camera_motion),
        MenuItem::LowLag if settings.low_lag == 2 => tr.tr("ui.low_lag.boost").to_owned(),
        MenuItem::LowLag => on_off(tr, settings.low_lag > 0).to_owned(),
        MenuItem::FrameWarp => on_off(tr, settings.frame_warp).to_owned(),
        MenuItem::VSync => on_off(tr, settings.vsync).to_owned(),
        MenuItem::FrameLimit => on_off(tr, settings.frame_limit).to_owned(),
        MenuItem::Fullscreen => on_off(tr, settings.fullscreen).to_owned(),
        MenuItem::Quality => tr
            .tr(match settings.quality {
                Some(QualityPreset::Low) => "ui.quality.low",
                Some(QualityPreset::Medium) => "ui.quality.medium",
                Some(QualityPreset::High) => "ui.quality.high",
                None => "ui.quality.custom",
            })
            .to_owned(),
        MenuItem::Resume | MenuItem::Restart | MenuItem::Quit => String::new(),
    }
}

fn pause_screen(
    c: &mut Canvas,
    tr: &Translator,
    frame: &OverlayFrame,
    selected: usize,
    settings: &MenuSettings,
    hits: &mut Vec<MenuHit>,
) {
    let (w, h) = (c.width, c.height);
    c.shape(Shape::Solid, [0.0, 0.0, w, h], INK, 0.95);

    let x = 120.0;
    let row = ((h - 290.0) / MenuItem::ALL.len() as f32).min(58.0);
    let row_width = 660.0;
    let value_x = x + 390.0;
    let mut y = h * 0.5 - row * MenuItem::ALL.len() as f32 * 0.5 - 40.0;
    c.text(Story, 58.0, x, y, BONE, 1.0, tr.tr("ui.pause.title"));
    y += 84.0;
    let top = y;
    for (i, item) in MenuItem::ALL.into_iter().enumerate() {
        let center = y + row * 0.5;
        let is_selected = i == selected;
        let key = match item {
            MenuItem::Restart if settings.restart_from_alley => "ui.death.from_alley",
            _ => item.key(),
        };
        if is_selected {
            c.shape(Shape::Ink { fray: 70.0, rough: 6.0, seed: 23.0 }, [x - 50.0, y + 1.0, row_width + 70.0, row - 2.0], BONE, 0.06);
            c.shape(Shape::Diamond, [x - 32.0, center - 7.0, 14.0, 14.0], BONE, 1.0);
        }
        c.text(if is_selected { StoryBold } else { Story }, 27.0, x, center, BONE, 1.0, tr.tr(key));
        hits.push(MenuHit { click: Click::Menu { item, step: 1 }, rect: c.to_px([x - 40.0, y, row_width + 50.0, row]) });
        if item.is_setting() {
            c.text(Label, 30.0, value_x, center - 2.0, ASH, 1.0, "‹");
            c.text(Label, 30.0, value_x + 236.0, center - 2.0, ASH, 1.0, "›");
            c.text_centered(Label, 23.0, [value_x + 124.0, center], BONE, 1.0, &setting_value(tr, item, settings));
            hits.push(MenuHit { click: Click::Menu { item, step: -1 }, rect: c.to_px([value_x - 20.0, y, 60.0, row]) });
        }
        y += row;
    }

    let right = x + row_width + 110.0;
    if right + 440.0 < w {
        c.shape(Shape::Solid, [right - 56.0, top, 1.5, y - top], BONE, 0.25);
        c.text(LabelBold, 17.0, right, top + 10.0, ASH, 1.0, tr.tr("ui.pause.controls"));
        controls(c, tr, right, top + 30.0, 1, 440.0);
    }
    if let Some(goal) = &frame.hud.objective_key {
        let text = format!("{}: {}", tr.tr("ui.hud.objective"), tr.tr(goal));
        let lines = c.wrap(Story, 22.0, w - x * 2.0, &text);
        c.lines(Story, 22.0, 30.0, [x, y + 34.0], ASH, &lines);
    }
}

const DEATH_HINTS: [&str; 4] = [
    "ui.death.hint_observe",
    "ui.death.hint_bell",
    "ui.death.hint_lantern",
    "ui.death.hint_trap",
];

fn outcome_screen(c: &mut Canvas, tr: &Translator, frame: &OverlayFrame, outcome: GameOutcome) {
    let (w, h) = (c.width, c.height);
    let age = frame.motion.outcome_age();
    let defeated = outcome == GameOutcome::Defeated;
    let fade = (age / if defeated { 1.1 } else { 0.8 }).clamp(0.0, 1.0);
    c.shape(Shape::Solid, [0.0, 0.0, w, h], INK, 0.94 * fade);

    let center = w * 0.5;
    let mut y = h * 0.36;
    c.opacity = fade;
    let (title, line, hint) = if defeated {
        let hint = DEATH_HINTS[frame.deaths.saturating_sub(1) as usize % DEATH_HINTS.len()];
        ("outcome.defeated", "ui.death.line", hint)
    } else {
        match frame.screen {
            OverlayScreen::PrologueOutcome { .. } => {
                ("ui.victory.prologue_title", "ui.victory.prologue_line", "ui.victory.hint")
            }
            _ => ("outcome.victory", "ui.victory.line", "ui.victory.hint"),
        }
    };
    c.text_centered(Story, 88.0, [center, y], BONE, 1.0, tr.tr(title));
    y += 78.0;
    let (rule, rgb) = if defeated { (320.0, EMBER) } else { (520.0, BONE) };
    c.shape(Shape::Ink { fray: 120.0, rough: 0.0, seed: 31.0 }, [center - rule * 0.5, y, rule, 3.0], rgb, 0.9);
    y += 48.0;
    for (size, step, rgb, key) in [(30.0, 42.0, BONE, line), (25.0, 36.0, ASH, hint)] {
        for text in c.wrap_balanced(Story, size, 860.0, tr.tr(key)) {
            c.text_centered(Story, size, [center, y], rgb, 1.0, &text);
            y += step;
        }
        y += 14.0;
    }
    y += 40.0;
    // What to do next, side by side.
    let retry = tr.tr(match frame.screen {
        OverlayScreen::PrologueOutcome { from_alley: true } if defeated => "ui.death.from_alley",
        _ if defeated => "ui.death.retry",
        _ => "ui.victory.replay",
    });
    let actions = [("R", retry), ("Esc", tr.tr("ui.outcome.menu"))];
    let widths = actions.map(|(key, text)| key_cap_width(c, 22.0, key) + 14.0 + c.measure(Story, 27.0, text));
    let gap = 70.0;
    let mut x = center - (widths[0] + gap + widths[1]) * 0.5;
    for ((key, text), width) in actions.into_iter().zip(widths) {
        let cap = key_cap(c, x, y, 22.0, key);
        c.text(Story, 27.0, x + cap + 14.0, y, BONE, 1.0, text);
        x += width + gap;
    }
    c.opacity = 1.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(rgb: Rgb) -> f32 {
        let l = rgb.map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) });
        0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]
    }

    fn contrast(a: f32, b: f32) -> f32 {
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_meets_contrast_on_its_backing() {
        // Ink strip over a light grey wall in full lantern light, the brightest scenery there is.
        let behind = luminance([0.72; 3]) * (1.0 - STRIP) + luminance(INK) * STRIP;
        for rgb in [BONE, ASH, EMBER_TEXT] {
            let ratio = contrast(luminance(rgb), behind);
            assert!(ratio >= 4.5, "{rgb:?} on ink: {ratio:.2}");
        }
        // Paper darkens to about 0.78 near its torn edge.
        let paper = luminance(PAPER) * 0.78;
        for rgb in [PAPER_INK, PAPER_FADED] {
            let ratio = contrast(luminance(rgb), paper);
            assert!(ratio >= 4.5, "{rgb:?} on paper: {ratio:.2}");
        }
    }

    #[test]
    fn menu_hit_areas_include_their_edges_once() {
        let hit = MenuHit { click: Click::Reply(1), rect: [10.0, 20.0, 30.0, 40.0] };
        assert!(hit.contains([10.0, 20.0]));
        assert!(!hit.contains([40.0, 30.0]));
    }
}
