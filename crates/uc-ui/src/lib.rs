//! Bilingual localization catalog, HUD state, and overlay timing.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use uc_core::{AlertState, GameOutcome, ItemKind, Locale, MusicSlot};

mod motion;
mod settings;

pub use motion::{
    CardView, HudEvents, HudMotion, ItemStrip, KeyHint, NotebookPage, TITLE_CARD_SECS, split_key_hint,
};
pub use settings::UserSettings;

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

fn normal_time() -> f32 {
    1.0
}

/// One thing the player is being taught right now.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct TutorialCard {
    /// Stable name such as `run`; a new id starts the card's entrance again.
    pub id: String,
    pub title_key: String,
    pub body_key: String,
    /// Locale keys of the key caps to draw, such as `key.shift`.
    pub key_cap_keys: Vec<String>,
    /// 0 to 1 while the player is doing it; 1 plays the "done" stroke.
    pub progress: f32,
}

/// A letter, list or diary page held up to read. Closed with E or Esc.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct NoteCard {
    pub title_key: String,
    /// One key per paragraph.
    pub body_keys: Vec<String>,
}

/// Snapshot of gameplay state shown by the Ink & Ember overlay.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HudState {
    /// Black bars of a cinematic moment: 0 = none, 1 = fully in. The rest of the HUD fades with them.
    #[serde(default)]
    pub letterbox: f32,
    /// Spoken or narrated line at the bottom of a cinematic moment.
    #[serde(default)]
    pub subtitle_key: Option<String>,
    /// How far the skip key has been held, 0 to 1.
    #[serde(default)]
    pub skip_progress: f32,
    /// 1 = a clear ordinary day, 0 = the grim light of an invasion.
    #[serde(default)]
    pub daylight: f32,
    /// Speed of time, for the picture and the sound. 1 = normal.
    #[serde(default = "normal_time")]
    pub time_scale: f32,
    #[serde(default)]
    pub tutorial: Option<TutorialCard>,
    /// Which track of the prologue plays. `None` leaves the choice to the common rules.
    #[serde(default)]
    pub music_slot: Option<MusicSlot>,
    /// A page the player is reading. It covers the picture until the simulation clears it.
    #[serde(default)]
    pub note: Option<NoteCard>,
    /// What the player carries, with counts. The strip shows for a moment whenever this changes.
    #[serde(default)]
    pub items: Vec<(ItemKind, u32)>,
    /// A thought that helps with a puzzle. Shown as a quiet line for as long as it is set.
    #[serde(default)]
    pub hint_key: Option<String>,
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
    #[serde(default)]
    pub contagion_intensity: f32,
    #[serde(default)]
    pub rift_escalation: f32,
    #[serde(default)]
    pub dialogue_active: bool,
    #[serde(default)]
    pub beat_label_key: Option<String>,
    /// Current goal shown at the top left.
    #[serde(default)]
    pub objective_key: Option<String>,
    /// Where the goal is: turn needed to face it in radians (positive = right), then metres.
    #[serde(default)]
    pub objective_bearing: Option<[f32; 2]>,
    /// Counts every toast, so the overlay can restart its fade even when the text repeats.
    #[serde(default)]
    pub toast_seq: u32,
    #[serde(default)]
    pub dialogue_speaker_key: Option<String>,
    #[serde(default)]
    pub dialogue_text_key: Option<String>,
    /// Reply labels in the order of keys 1, 2, 3, 4.
    #[serde(default)]
    pub dialogue_option_keys: Vec<String>,
    /// Notebook page being filled in while observing: title key, then the unlocked entry keys.
    #[serde(default)]
    pub notebook_title_key: Option<String>,
    #[serde(default)]
    pub notebook_line_keys: Vec<String>,
}

impl Default for HudState {
    fn default() -> Self {
        Self {
            letterbox: 0.0,
            subtitle_key: None,
            skip_progress: 0.0,
            daylight: 0.0,
            time_scale: 1.0,
            tutorial: None,
            music_slot: None,
            note: None,
            items: Vec::new(),
            hint_key: None,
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
            contagion_intensity: 0.0,
            rift_escalation: 0.0,
            dialogue_active: false,
            beat_label_key: None,
            objective_key: None,
            objective_bearing: None,
            toast_seq: 0,
            dialogue_speaker_key: None,
            dialogue_text_key: None,
            dialogue_option_keys: Vec::new(),
            notebook_title_key: None,
            notebook_line_keys: Vec::new(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_catalog_lookup_and_fallback() {
        let en =
            r#"{"game.title": "The Unquenched", "hud.stamina": "Stamina", "only.en": "Fallback"}"#;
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
        assert_eq!(
            catalog.tr(Locale::En, "prompt.cut_rope"),
            catalog.en["prompt.cut_rope"]
        );
    }

    #[test]
    fn overlay_keys_exist_in_both_languages() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/unquenched/locale");
        let catalog = LocaleCatalog::load_from_dir(&dir).expect("game locale dir should load");
        let ui_keys = |table: &BTreeMap<String, String>| -> Vec<String> {
            table
                .keys()
                .filter(|k| k.starts_with("ui.") || k.starts_with("key."))
                .cloned()
                .collect()
        };
        assert!(!ui_keys(&catalog.en).is_empty());
        assert_eq!(ui_keys(&catalog.en), ui_keys(&catalog.uk));
    }
}
