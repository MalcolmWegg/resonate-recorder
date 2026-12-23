//! Persisted desktop preferences that must survive a restart: the selected audio interface
//! (so a cart never comes back up silently with no input) and the LAN Companion opt-in.
//! Stored as `desktop-settings.json` in the runtime config dir (next to the app in portable
//! mode, per-user AppData otherwise).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::tc_settings::TcSettings;

const SETTINGS_FILE: &str = "desktop-settings.json";
/// Serialises load-modify-save (the timecode clock saves from its own thread).
static UPDATE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    /// Last audio input the operator selected (`None` = none selected).
    pub audio_input_id: Option<String>,
    pub audio_output_id: Option<String>,
    /// Recording folders (`None` = the default folder / no backup).
    pub primary_dir: Option<String>,
    pub backup_dir: Option<String>,
    /// LAN Companion / Stream Deck HTTP server — off unless the operator turns it on.
    pub companion_enabled: bool,
    /// Let devices on the LAN view sides / status and pin cues without the PIN.
    /// REC / STOP / slate still need it. Off unless the operator turns it on.
    pub companion_view_without_pin: bool,
    /// Format, tracks, patching and output routing (`None` = never saved yet).
    pub cart: Option<crate::cart_setup::CartSetup>,
    /// Timecode mode, user bits and the running clock.
    pub tc: TcSettings,
}

fn settings_path() -> PathBuf {
    rr_storage::resolve_current_exe_paths(None, false)
        .config_dir
        .join(SETTINGS_FILE)
}

pub fn load_from(path: &Path) -> AppSettings {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Atomic write (temp file + rename) so a crash never leaves a half-written file.
pub fn save_to(path: &Path, settings: &AppSettings) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("create settings dir: {e}"))?;
    }
    let json =
        serde_json::to_string_pretty(settings).map_err(|e| format!("encode settings: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|e| format!("write settings: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("save settings: {e}"))
}

pub fn load() -> AppSettings {
    load_from(&settings_path())
}

/// Load, modify and save the settings file.
pub fn update(f: impl FnOnce(&mut AppSettings)) -> Result<(), String> {
    let _guard = UPDATE_LOCK.lock();
    let path = settings_path();
    let mut s = load_from(&path);
    f(&mut s);
    save_to(&path, &s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_defaults_to_companion_off() {
        let dir = std::env::temp_dir().join(format!("rr-settings-{}", std::process::id()));
        let path = dir.join(SETTINGS_FILE);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(load_from(&path), AppSettings::default());
        assert!(!AppSettings::default().companion_enabled);
        assert!(!AppSettings::default().companion_view_without_pin);
        // Files written before the setting existed load with it off.
        assert!(
            !serde_json::from_str::<AppSettings>(r#"{"companionEnabled":true}"#)
                .unwrap_or_default()
                .companion_view_without_pin
        );
        let s = AppSettings {
            audio_input_id: Some("hw:CARD=US16x08".into()),
            audio_output_id: Some("default".into()),
            primary_dir: Some("/media/rec".into()),
            backup_dir: None,
            companion_enabled: true,
            companion_view_without_pin: true,
            cart: Some(crate::cart_setup::CartSetup::default()),
            tc: TcSettings {
                mode: crate::tc_settings::TcMode::FreeRun,
                saved: Some(crate::tc_settings::SavedTc {
                    tc_us: 86_486_000_000,
                    unix_us: 1_798_000_000_000_000,
                    fps: "23.976".into(),
                    from_ltc: false,
                }),
                ..TcSettings::default()
            },
        };
        assert!(save_to(&path, &s).is_ok());
        assert_eq!(load_from(&path), s);
        let _ = fs::remove_dir_all(&dir);
    }
}
