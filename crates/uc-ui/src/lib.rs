//! Bilingual localization catalog and minimal Style A Ink & Ember HUD state/quads.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use uc_core::{AlertState, GameOutcome, Locale};

/// Heavy ink frame color (Style A near-monochrome ink shadow).
const INK_FRAME: [f32; 4] = [0.03, 0.03, 0.035, 0.88];
/// Recessed trough background behind bars and pips.
const INK_TROUGH: [f32; 4] = [0.10, 0.10, 0.11, 0.72];
/// Muted bone-grey stamina fill (matches Ink & Ember monochrome UI).
const BONE_STAMINA: [f32; 4] = [0.76, 0.74, 0.70, 0.90];
/// Calm ash-grey health fill when healthy (>= 0.85).
const HEALTH_CALM_RGB: [f32; 3] = [0.66, 0.66, 0.65];
/// Muted ember-orange strictly reserved for fire, cores, Rifts, Gifts, stitching, and warnings.
const EMBER_ORANGE: [f32; 4] = [0.95, 0.38, 0.08, 0.95];
/// Bright inner core of a lit lantern flame pip.
const EMBER_CORE: [f32; 4] = [1.0, 0.68, 0.24, 0.95];
/// Pale ash-grey alert strip for suspicious/searching states.
const ALERT_SUSPICIOUS: [f32; 4] = [0.72, 0.72, 0.70, 0.85];
/// Muted warm bone strip when a monster is staggered.
const ALERT_STAGGERED: [f32; 4] = [0.78, 0.74, 0.66, 0.88];
/// Unobtrusive dim grey dot when calm.
const ALERT_CALM: [f32; 4] = [0.38, 0.38, 0.40, 0.55];
/// Subtle pale bone / green-grey accent on Victory.
const OUTCOME_VICTORY: [f32; 4] = [0.72, 0.78, 0.71, 0.92];
/// Muted slate-bone fill for stealth/hidden pips.
const STEALTH_LIT: [f32; 4] = [0.64, 0.66, 0.68, 0.88];
/// Dark ink slot for inactive pips.
const PIP_EMPTY: [f32; 4] = [0.16, 0.16, 0.18, 0.65];
/// Unlit lantern glass ash tone (no ember orange).
const LANTERN_UNLIT: [f32; 4] = [0.22, 0.22, 0.24, 0.72];
/// Muted brass-grey decoy bell pip.
const BELL_PIP: [f32; 4] = [0.72, 0.70, 0.64, 0.90];
/// Notebook ink/paper observation progress fill.
const OBSERVE_FILL: [f32; 4] = [0.84, 0.81, 0.74, 0.92];
/// Bone-grey remnant progress tick.
const REMNANT_PIP: [f32; 4] = [0.78, 0.76, 0.72, 0.90];
/// Slate-grey observation log tick.
const NOTEBOOK_PIP: [f32; 4] = [0.58, 0.60, 0.63, 0.88];

const MAX_BELL_PIPS: u32 = 8;
const MIN_BELL_SLOTS: u32 = 3;
const MAX_COUNTER_PIPS: u32 = 6;
const STEALTH_PIP_COUNT: usize = 4;

/// Deterministic bilingual string catalog backed by sorted `BTreeMap`s.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct LocaleCatalog {
    pub en: BTreeMap<String, String>,
    pub uk: BTreeMap<String, String>,
}

impl LocaleCatalog {
    /// Parses English and Ukrainian locale tables from JSON strings.
    pub fn from_json_strs(en_json: &str, uk_json: &str) -> Result<Self, String> {
        let en: BTreeMap<String, String> = serde_json::from_str(en_json)
            .map_err(|err| format!("failed to parse en.json: {err}"))?;
        let uk: BTreeMap<String, String> = serde_json::from_str(uk_json)
            .map_err(|err| format!("failed to parse uk.json: {err}"))?;
        Ok(Self { en, uk })
    }

    /// Loads `en.json` and `uk.json` from the given locale directory.
    pub fn load_from_dir(dir: &Path) -> Result<Self, String> {
        let en_path = dir.join("en.json");
        let uk_path = dir.join("uk.json");
        let en_json = std::fs::read_to_string(&en_path)
            .map_err(|err| format!("failed to read {}: {err}", en_path.display()))?;
        let uk_json = std::fs::read_to_string(&uk_path)
            .map_err(|err| format!("failed to read {}: {err}", uk_path.display()))?;
        Self::from_json_strs(&en_json, &uk_json)
    }

    /// Looks up `key` in `locale`, falling back to `en`, then to `key` itself.
    pub fn tr<'a>(&'a self, locale: Locale, key: &'a str) -> &'a str {
        let primary = match locale {
            Locale::En => &self.en,
            Locale::Uk => &self.uk,
        };
        primary
            .get(key)
            .or_else(|| self.en.get(key))
            .map(String::as_str)
            .unwrap_or(key)
    }

    /// Returns the number of canonical keys registered in the primary (`en`) catalog.
    pub fn key_count(&self) -> usize {
        self.en.len()
    }
}

/// Snapshot of gameplay telemetry rendered as minimal Ink & Ember HUD primitives.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HudState {
    pub locale: Locale,
    pub stamina_ratio: f32,
    pub health_ratio: f32,
    pub hidden_factor: f32,
    pub lantern_lit: bool,
    pub bells_remaining: u32,
    pub alert_state: AlertState,
    pub observe_progress: f32,
    pub observed_kinds: u32,
    pub cores_absorbed: u32,
    pub remnants_collected: u32,
    pub outcome: GameOutcome,
    pub context_prompt_key: Option<String>,
    pub last_toast_key: Option<String>,
}

impl Default for HudState {
    fn default() -> Self {
        Self {
            locale: Locale::En,
            stamina_ratio: 1.0,
            health_ratio: 1.0,
            hidden_factor: 0.0,
            lantern_lit: true,
            bells_remaining: 3,
            alert_state: AlertState::Calm,
            observe_progress: 0.0,
            observed_kinds: 0,
            cores_absorbed: 0,
            remnants_collected: 0,
            outcome: GameOutcome::Playing,
            context_prompt_key: None,
            last_toast_key: None,
        }
    }
}

/// Axis-aligned quad in normalized `[0.0..1.0]` screen space (origin top-left).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HudQuad {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: [f32; 4],
}

fn clamp01(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn push_clamped(out: &mut Vec<HudQuad>, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
    if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() {
        return;
    }
    let x1 = x.clamp(0.0, 1.0);
    let y1 = y.clamp(0.0, 1.0);
    let x2 = (x + w).clamp(0.0, 1.0);
    let y2 = (y + h).clamp(0.0, 1.0);
    let cw = (x2 - x1).max(0.0);
    let ch = (y2 - y1).max(0.0);
    if cw <= 0.0 || ch <= 0.0 {
        return;
    }
    out.push(HudQuad {
        x: x1,
        y: y1,
        w: cw,
        h: ch,
        color: [
            clamp01(color[0]),
            clamp01(color[1]),
            clamp01(color[2]),
            clamp01(color[3]),
        ],
    });
}

fn health_fill_color(health_ratio: f32) -> [f32; 4] {
    if health_ratio >= 0.85 {
        return [HEALTH_CALM_RGB[0], HEALTH_CALM_RGB[1], HEALTH_CALM_RGB[2], 0.92];
    }
    let t = ((0.85 - health_ratio) / 0.85).clamp(0.0, 1.0);
    [
        HEALTH_CALM_RGB[0] + (EMBER_ORANGE[0] - HEALTH_CALM_RGB[0]) * t,
        HEALTH_CALM_RGB[1] + (EMBER_ORANGE[1] - HEALTH_CALM_RGB[1]) * t,
        HEALTH_CALM_RGB[2] + (EMBER_ORANGE[2] - HEALTH_CALM_RGB[2]) * t,
        0.92 + (0.95 - 0.92) * t,
    ]
}

const BAR_FRAME_PAD: f32 = 0.003;

fn push_framed_bar(
    out: &mut Vec<HudQuad>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    ratio: f32,
    fill_color: [f32; 4],
) {
    push_clamped(
        out,
        x - BAR_FRAME_PAD,
        y - BAR_FRAME_PAD,
        w + BAR_FRAME_PAD * 2.0,
        h + BAR_FRAME_PAD * 2.0,
        INK_FRAME,
    );
    push_clamped(out, x, y, w, h, INK_TROUGH);
    let fill_w = w * clamp01(ratio);
    if fill_w > 0.0 {
        push_clamped(out, x, y, fill_w, h, fill_color);
    }
}

/// Builds minimal Style A (Ink & Ember) HUD quads from a telemetry snapshot.
pub fn build_hud_quads(state: &HudState) -> Vec<HudQuad> {
    let mut quads = Vec::with_capacity(48);

    let stamina = clamp01(state.stamina_ratio);
    let health = clamp01(state.health_ratio);
    let hidden = clamp01(state.hidden_factor);
    let observe = clamp01(state.observe_progress);

    // Bottom-left stamina bar + thin health bar directly above it.
    let bar_x = 0.032;
    let bar_w = 0.19;

    let stam_y = 0.928;
    let stam_h = 0.014;
    push_framed_bar(&mut quads, bar_x, stam_y, bar_w, stam_h, stamina, BONE_STAMINA);

    let hp_y = 0.906;
    let hp_h = 0.010;
    push_framed_bar(
        &mut quads,
        bar_x,
        hp_y,
        bar_w,
        hp_h,
        health,
        health_fill_color(health),
    );

    // Lantern flame pip (ember-orange strictly only when lit) & bell pips above health bar.
    let pip_y = 0.875;
    push_clamped(&mut quads, bar_x - 0.002, pip_y - 0.002, 0.016, 0.022, INK_FRAME);
    if state.lantern_lit {
        push_clamped(&mut quads, bar_x + 0.001, pip_y + 0.001, 0.010, 0.016, EMBER_ORANGE);
        push_clamped(&mut quads, bar_x + 0.0035, pip_y + 0.005, 0.005, 0.008, EMBER_CORE);
    } else {
        push_clamped(&mut quads, bar_x + 0.001, pip_y + 0.001, 0.010, 0.016, LANTERN_UNLIT);
    }

    let bells = state.bells_remaining.min(MAX_BELL_PIPS);
    let bell_slots = bells.max(MIN_BELL_SLOTS);
    let bell_start_x = bar_x + 0.026;
    let bell_w = 0.009;
    let bell_h = 0.015;
    let bell_step = 0.014;
    for i in 0..bell_slots {
        let bx = bell_start_x + i as f32 * bell_step;
        let by = pip_y + 0.001;
        push_clamped(&mut quads, bx - 0.0015, by - 0.0015, bell_w + 0.003, bell_h + 0.003, INK_FRAME);
        let color = if i < bells { BELL_PIP } else { PIP_EMPTY };
        push_clamped(&mut quads, bx, by, bell_w, bell_h, color);
    }

    // Left-edge subtle stealth / hidden indicator pip bar (bottom pip fills first).
    let stealth_x = 0.022;
    let stealth_w = 0.007;
    let stealth_pip_h = 0.026;
    let stealth_step = 0.034;
    let stealth_top_y = 0.432;
    let total_stealth_h = (STEALTH_PIP_COUNT as f32 - 1.0) * stealth_step + stealth_pip_h;
    push_clamped(
        &mut quads,
        stealth_x - 0.003,
        stealth_top_y - 0.004,
        stealth_w + 0.006,
        total_stealth_h + 0.008,
        INK_FRAME,
    );
    let lit_level = hidden * STEALTH_PIP_COUNT as f32;
    for i in 0..STEALTH_PIP_COUNT {
        let from_bottom = (STEALTH_PIP_COUNT - 1 - i) as f32;
        let py = stealth_top_y + i as f32 * stealth_step;
        push_clamped(&mut quads, stealth_x, py, stealth_w, stealth_pip_h, PIP_EMPTY);
        let pip_fill = (lit_level - from_bottom).clamp(0.0, 1.0);
        if pip_fill > 0.0 {
            let fh = stealth_pip_h * pip_fill;
            push_clamped(
                &mut quads,
                stealth_x,
                py + (stealth_pip_h - fh),
                stealth_w,
                fh,
                STEALTH_LIT,
            );
        }
    }

    // Subtle bottom-right progression ticks (only shown when > 0).
    let tick_right_edge = 0.968;
    let tick_w = 0.008;
    let tick_step = 0.012;
    for i in 0..state.cores_absorbed.min(MAX_COUNTER_PIPS) {
        let tx = tick_right_edge - (i as f32 + 1.0) * tick_step + 0.004;
        push_clamped(&mut quads, tx - 0.0015, 0.928 - 0.0015, tick_w + 0.003, 0.013, INK_FRAME);
        push_clamped(&mut quads, tx, 0.928, tick_w, 0.010, EMBER_ORANGE);
    }
    for i in 0..state.remnants_collected.min(MAX_COUNTER_PIPS) {
        let tx = tick_right_edge - (i as f32 + 1.0) * tick_step + 0.004;
        push_clamped(&mut quads, tx - 0.0015, 0.908 - 0.0015, tick_w + 0.003, 0.011, INK_FRAME);
        push_clamped(&mut quads, tx, 0.908, tick_w, 0.008, REMNANT_PIP);
    }
    for i in 0..state.observed_kinds.min(MAX_COUNTER_PIPS) {
        let tx = tick_right_edge - (i as f32 + 1.0) * tick_step + 0.004;
        push_clamped(&mut quads, tx - 0.0015, 0.890 - 0.0015, tick_w + 0.003, 0.009, INK_FRAME);
        push_clamped(&mut quads, tx, 0.890, tick_w, 0.006, NOTEBOOK_PIP);
    }

    // Center-bottom Notebook observation progress bar when observing.
    if observe > 0.0 {
        let obs_w = 0.24;
        let obs_x = 0.5 - obs_w * 0.5;
        let obs_y = 0.862;
        let obs_h = 0.008;
        push_framed_bar(
            &mut quads,
            obs_x,
            obs_y,
            obs_w,
            obs_h,
            observe,
            OBSERVE_FILL,
        );
    }

    // Top-center alert state / run outcome accent strip.
    let strip_x = 0.43;
    let strip_w = 0.14;
    let strip_y = 0.032;
    let strip_h = 0.010;
    match state.outcome {
        GameOutcome::Victory => {
            push_clamped(
                &mut quads,
                strip_x - 0.024,
                strip_y - 0.003,
                strip_w + 0.048,
                strip_h + 0.006,
                INK_FRAME,
            );
            push_clamped(
                &mut quads,
                strip_x - 0.020,
                strip_y,
                strip_w + 0.040,
                strip_h,
                OUTCOME_VICTORY,
            );
            // Thin top/bottom framing rule for run completion.
            push_clamped(&mut quads, 0.0, 0.0, 1.0, 0.005, OUTCOME_VICTORY);
            push_clamped(&mut quads, 0.0, 0.995, 1.0, 0.005, OUTCOME_VICTORY);
        }
        GameOutcome::Defeated => {
            push_clamped(
                &mut quads,
                strip_x - 0.024,
                strip_y - 0.003,
                strip_w + 0.048,
                strip_h + 0.006,
                INK_FRAME,
            );
            push_clamped(
                &mut quads,
                strip_x - 0.020,
                strip_y,
                strip_w + 0.040,
                strip_h,
                EMBER_ORANGE,
            );
            push_clamped(&mut quads, 0.0, 0.0, 1.0, 0.006, EMBER_ORANGE);
            push_clamped(&mut quads, 0.0, 0.994, 1.0, 0.006, EMBER_ORANGE);
        }
        GameOutcome::Playing => {
            push_clamped(
                &mut quads,
                strip_x - 0.003,
                strip_y - 0.003,
                strip_w + 0.006,
                strip_h + 0.006,
                INK_FRAME,
            );
            match state.alert_state {
                AlertState::Chasing => {
                    push_clamped(&mut quads, strip_x, strip_y, strip_w, strip_h, EMBER_ORANGE);
                }
                AlertState::Suspicious | AlertState::Searching => {
                    let half_w = strip_w * 0.55;
                    push_clamped(
                        &mut quads,
                        0.5 - half_w * 0.5,
                        strip_y,
                        half_w,
                        strip_h,
                        ALERT_SUSPICIOUS,
                    );
                }
                AlertState::Staggered => {
                    let seg_w = strip_w * 0.35;
                    push_clamped(
                        &mut quads,
                        0.5 - seg_w * 0.5,
                        strip_y,
                        seg_w,
                        strip_h,
                        ALERT_STAGGERED,
                    );
                }
                AlertState::Calm | AlertState::Dead => {
                    let dot_w = 0.010;
                    push_clamped(
                        &mut quads,
                        0.5 - dot_w * 0.5,
                        strip_y + 0.001,
                        dot_w,
                        strip_h - 0.002,
                        ALERT_CALM,
                    );
                }
            }
        }
    }

    quads
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_all_bounded(quads: &[HudQuad]) {
        assert!(!quads.is_empty(), "HUD quads must not be empty");
        for q in quads {
            assert!(
                q.x >= 0.0 && q.y >= 0.0 && q.w > 0.0 && q.h > 0.0,
                "invalid quad origin/size: {q:?}"
            );
            assert!(
                q.x + q.w <= 1.0 + 1e-6 && q.y + q.h <= 1.0 + 1e-6,
                "quad exceeds normalized viewport: {q:?}"
            );
            for c in q.color {
                assert!((0.0..=1.0).contains(&c), "color out of range: {q:?}");
            }
        }
    }

    fn is_ember(color: [f32; 4]) -> bool {
        color[0] > 0.85 && color[1] > 0.25 && color[1] < 0.75 && color[2] < 0.30
    }

    #[test]
    fn locale_catalog_lookup_and_fallback() {
        let en = r#"{"game.title": "The Unquenched", "hud.stamina": "Stamina", "only.en": "Fallback"}"#;
        let uk = r#"{"game.title": "Незгаслі"}"#;
        let catalog = LocaleCatalog::from_json_strs(en, uk).expect("valid locale JSON");

        assert_eq!(catalog.key_count(), 3);
        assert_eq!(catalog.tr(Locale::En, "game.title"), "The Unquenched");
        assert_eq!(catalog.tr(Locale::Uk, "game.title"), "Незгаслі");
        // Missing Ukrainian entry falls back to English.
        assert_eq!(catalog.tr(Locale::Uk, "only.en"), "Fallback");
        assert_eq!(catalog.tr(Locale::Uk, "hud.stamina"), "Stamina");
        // Missing key in both locales falls back to the key string itself.
        assert_eq!(catalog.tr(Locale::En, "missing.key"), "missing.key");
        assert_eq!(catalog.tr(Locale::Uk, "missing.key"), "missing.key");
    }

    #[test]
    fn locale_catalog_loads_game_directory() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/unquenched/locale");
        let catalog = LocaleCatalog::load_from_dir(&dir).expect("game locale dir should load");
        assert!(catalog.key_count() >= 60);
        assert_eq!(catalog.tr(Locale::Uk, "game.title"), "Незгаслі");
        assert_eq!(catalog.tr(Locale::En, "prompt.cut_rope"), catalog.en["prompt.cut_rope"]);
    }

    #[test]
    fn hud_quads_bounded_across_states_and_ember_discipline() {
        let calm_unlit = HudState {
            lantern_lit: false,
            ..HudState::default()
        };
        let quads_calm = build_hud_quads(&calm_unlit);
        assert_all_bounded(&quads_calm);
        assert!(
            quads_calm.iter().all(|q| !is_ember(q.color)),
            "calm unlit healthy state must not emit ember-orange quads"
        );

        let lit_chasing = HudState {
            alert_state: AlertState::Chasing,
            hidden_factor: 0.75,
            observe_progress: 0.5,
            observed_kinds: 2,
            cores_absorbed: 1,
            remnants_collected: 1,
            bells_remaining: 2,
            health_ratio: 0.4,
            ..HudState::default()
        };
        let quads_chase = build_hud_quads(&lit_chasing);
        assert_all_bounded(&quads_chase);
        assert!(quads_chase.iter().any(|q| is_ember(q.color)));
        assert!(quads_chase.len() > quads_calm.len());

        let victory = HudState {
            outcome: GameOutcome::Victory,
            lantern_lit: false,
            ..HudState::default()
        };
        let quads_victory = build_hud_quads(&victory);
        assert_all_bounded(&quads_victory);
        assert!(quads_victory.iter().any(|q| q.color == OUTCOME_VICTORY));
        assert!(quads_victory.iter().all(|q| !is_ember(q.color)));

        let defeated = HudState {
            outcome: GameOutcome::Defeated,
            health_ratio: 0.0,
            stamina_ratio: 0.0,
            lantern_lit: false,
            ..HudState::default()
        };
        let quads_defeated = build_hud_quads(&defeated);
        assert_all_bounded(&quads_defeated);
        assert!(quads_defeated.iter().any(|q| q.color == EMBER_ORANGE));
    }

    #[test]
    fn hud_bars_scale_widths_and_clamp_out_of_range_values() {
        let full = build_hud_quads(&HudState::default());
        let partial = build_hud_quads(&HudState {
            stamina_ratio: 0.5,
            health_ratio: 0.25,
            observe_progress: 0.6,
            ..HudState::default()
        });
        assert_all_bounded(&full);
        assert_all_bounded(&partial);

        // Stamina bar sits at y = 0.928, h = 0.014, x = 0.032.
        let find_bar = |quads: &[HudQuad], y: f32, h: f32| {
            quads
                .iter()
                .filter(|q| (q.x - 0.032).abs() < 1e-5 && (q.y - y).abs() < 1e-5 && (q.h - h).abs() < 1e-5)
                .map(|q| q.w)
                .fold(f32::INFINITY, f32::min)
        };
        let full_stam = find_bar(&full, 0.928, 0.014);
        let half_stam = find_bar(&partial, 0.928, 0.014);
        assert!((full_stam - 0.19).abs() < 1e-5);
        assert!((half_stam - 0.095).abs() < 1e-5);

        let full_hp = find_bar(&full, 0.906, 0.010);
        let quarter_hp = find_bar(&partial, 0.906, 0.010);
        assert!((full_hp - 0.19).abs() < 1e-5);
        assert!((quarter_hp - 0.0475).abs() < 1e-5);

        let obs_fill = partial
            .iter()
            .filter(|q| (q.y - 0.862).abs() < 1e-5 && (q.h - 0.008).abs() < 1e-5 && q.color == OBSERVE_FILL)
            .map(|q| q.w)
            .next()
            .expect("observe progress fill quad should exist");
        assert!((obs_fill - 0.24 * 0.6).abs() < 1e-5);

        // Out-of-range ratios and counts must still produce bounded quads.
        let extreme = build_hud_quads(&HudState {
            stamina_ratio: 2.5,
            health_ratio: -0.5,
            hidden_factor: f32::NAN,
            observe_progress: 9.0,
            bells_remaining: 99,
            cores_absorbed: 99,
            remnants_collected: 99,
            observed_kinds: 99,
            ..HudState::default()
        });
        assert_all_bounded(&extreme);
    }
}
