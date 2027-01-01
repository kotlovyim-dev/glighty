//! Player settings kept between runs in a small JSON file.
//!
//! Everything fails quietly: without a readable file the defaults apply, and a disk that cannot
//! be written to only means that the next run starts with the old settings.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uc_core::Locale;

const FOLDER: &str = "TheUnquenched";
const FILE: &str = "settings.json";

/// What the pause menu can change. Unknown or missing entries fall back to the defaults.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct UserSettings {
    pub locale: Locale,
    /// Sound effect volume in tenths, 0 to 10.
    pub effects_volume: u8,
    /// Music volume in tenths, 0 to 10.
    pub music_volume: u8,
    /// Mouse speed in tenths, 2 to 20. 10 is the normal speed.
    pub mouse_speed: u8,
    pub reduced_flash: bool,
    /// How much the camera moves by itself, in percent: 0, 50 or 100.
    pub camera_motion: u8,
    /// 0 off, 1 on, 2 on with boost.
    pub low_lag: u8,
    pub vsync: bool,
    /// Slides the finished picture to the newest mouse position.
    pub frame_warp: bool,
    /// Keeps the picture rate just under what the monitor shows.
    pub frame_limit: bool,
    /// `low`, `medium` or `high`.
    pub quality: String,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            locale: Locale::En,
            effects_volume: 10,
            music_volume: 10,
            mouse_speed: 10,
            reduced_flash: false,
            camera_motion: 100,
            low_lag: 1,
            vsync: true,
            frame_warp: true,
            frame_limit: false,
            quality: "high".into(),
        }
    }
}

impl UserSettings {
    /// The file in the user's normal configuration folder, if the system names one.
    pub fn default_path() -> Option<PathBuf> {
        let folder = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let base = if cfg!(windows) {
            folder("APPDATA")
        } else if cfg!(target_os = "macos") {
            folder("HOME").map(|home| home.join("Library/Application Support"))
        } else {
            folder("XDG_CONFIG_HOME").or_else(|| folder("HOME").map(|home| home.join(".config")))
        };
        base.map(|base| base.join(FOLDER).join(FILE))
    }

    /// Reads the file, or returns `None` when it is missing or damaged.
    pub fn load(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut settings: Self = serde_json::from_str(&text).ok()?;
        settings.effects_volume = settings.effects_volume.min(10);
        settings.music_volume = settings.music_volume.min(10);
        settings.mouse_speed = settings.mouse_speed.clamp(2, 20);
        settings.camera_motion = settings.camera_motion.min(100) / 50 * 50;
        settings.low_lag = settings.low_lag.min(2);
        Some(settings)
    }

    /// Writes a new file first and then swaps it in, so a crash never leaves half a file.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let fresh = path.with_extension("json.new");
        std::fs::write(&fresh, text)?;
        std::fs::rename(&fresh, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip_and_damage() {
        let folder = std::env::temp_dir().join(format!("uc_settings_test_{}", std::process::id()));
        let path = folder.join("deeper").join(FILE);
        assert_eq!(UserSettings::load(&path), None);

        let settings = UserSettings {
            locale: Locale::Uk,
            effects_volume: 3,
            mouse_speed: 14,
            ..UserSettings::default()
        };
        settings.save(&path).expect("temp folder is writable");
        assert_eq!(UserSettings::load(&path), Some(settings));

        std::fs::write(&path, r#"{"mouse_speed": 200, "camera_motion": 77, "low_lag": 9, "from_the_future": 1}"#).unwrap();
        let loaded = UserSettings::load(&path).expect("partial files still load");
        assert_eq!((loaded.mouse_speed, loaded.effects_volume), (20, 10));
        assert_eq!((loaded.camera_motion, loaded.low_lag), (50, 2));

        std::fs::write(&path, "{ broken").unwrap();
        assert_eq!(UserSettings::load(&path), None);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
