//! Persisted desktop preferences that must survive a restart: the selected audio interface
//! (so a cart never comes back up silently with no input) and the LAN Companion opt-in.
//! Stored as `desktop-settings.json` in the runtime config dir (next to the app in portable
//! mode, per-user AppData otherwise).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::tc_settings::TcSettings;

const SETTINGS_FILE: &str = "desktop-settings.json";
/// Serialises load-modify-save (the timecode clock saves from its own thread).
static UPDATE_LOCK: Mutex<()> = Mutex::new(());
/// Why the last save failed. `None` = the settings are on the disk.
static SAVE_ERROR: Mutex<Option<String>> = Mutex::new(None);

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
    /// The Always-Record safety tape (`None` = never set up).
    pub always_record: Option<crate::always_record_bridge::AlwaysRecordConfigDto>,
    /// Timecode mode, user bits and the running clock.
    pub tc: TcSettings,
    /// Recorder and windows as two programs (`two_programs`), from the next start on.
    pub separate_recorder: bool,
}

fn settings_path() -> PathBuf {
    rr_storage::resolve_current_exe_paths(None, false)
        .config_dir
        .join(SETTINGS_FILE)
}

fn read(path: &Path) -> Option<AppSettings> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// The settings as they were one save earlier.
fn older(path: &Path) -> PathBuf {
    path.with_extension("json.bak")
}

pub fn load_from(path: &Path) -> AppSettings {
    read(path)
        .or_else(|| read(&older(path)))
        .unwrap_or_default()
}

/// What to tell the operator when the settings could not be read. `None` = all is well.
fn problem_with(path: &Path) -> Option<&'static str> {
    if read(path).is_some() {
        None
    } else if read(&older(path)).is_some() {
        Some("SETTINGS FILE DAMAGED — the copy from one save earlier is used. Check folders and tracks before you roll")
    } else if path.exists() || older(path).exists() {
        Some("SETTINGS FILE DAMAGED — default folder, no backup, no interface. Set them again before you roll")
    } else {
        None
    }
}

pub fn problem() -> Option<&'static str> {
    problem_with(&settings_path())
}

/// Put the good copy in the place of a damaged file, so that there are two again.
fn mend_at(path: &Path) {
    if let (None, Some(good)) = (read(path), read(&older(path))) {
        let _ = save_to(path, &good);
    }
}

/// At the start, after [`problem`] was asked for.
pub fn mend() {
    let _guard = UPDATE_LOCK.lock();
    mend_at(&settings_path());
}

/// Write to a temp file, then rename. The old file stays as a second copy.
pub fn save_to(path: &Path, settings: &AppSettings) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("create settings dir: {e}"))?;
    }
    let json =
        serde_json::to_string_pretty(settings).map_err(|e| format!("encode settings: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    let mut file = fs::File::create(&tmp).map_err(|e| format!("write settings: {e}"))?;
    // Without the sync a power cut can leave an empty file behind.
    file.write_all(json.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("write settings: {e}"))?;
    drop(file);
    if read(path).is_some() {
        fs::rename(path, older(path)).map_err(|e| format!("keep old settings: {e}"))?;
    }
    fs::rename(&tmp, path).map_err(|e| format!("save settings: {e}"))
}

pub fn save_error() -> Option<String> {
    SAVE_ERROR.lock().ok()?.clone()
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
    let res = save_to(&path, &s);
    if let Ok(mut e) = SAVE_ERROR.lock() {
        *e = res.as_ref().err().cloned();
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_cut_off_by_a_power_cut_does_not_reset_the_cart() {
        let dir = std::env::temp_dir().join(format!("rr-settings-cut-{}", std::process::id()));
        let path = dir.join(SETTINGS_FILE);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(problem_with(&path), None, "a first start is no problem");
        let s = AppSettings {
            primary_dir: Some("/media/rec".into()),
            backup_dir: Some("/media/backup".into()),
            ..AppSettings::default()
        };
        assert!(save_to(&path, &s).is_ok());
        assert!(save_to(&path, &s).is_ok());
        assert_eq!(problem_with(&path), None);

        for rest in ["", "{\"primaryDir\": \"/med"] {
            fs::write(&path, rest).expect("cut");
            assert_eq!(load_from(&path), s, "folders lost after {rest:?}");
            assert!(problem_with(&path).is_some(), "the operator is not told");
        }
        mend_at(&path);
        assert_eq!(read(&path).as_ref(), Some(&s), "only one good copy left");
        assert_eq!(read(&older(&path)).as_ref(), Some(&s));
        fs::write(&path, "").expect("cut again");
        // Saving again must not replace the good copy with the damaged file.
        assert!(save_to(&path, &s).is_ok());
        assert_eq!(read(&older(&path)), Some(s));
        let _ = fs::remove_dir_all(&dir);
    }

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
            always_record: Some(crate::always_record_bridge::AlwaysRecordConfigDto {
                enabled: true,
                target_dir: "/media/scratch".into(),
                ..Default::default()
            }),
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
            separate_recorder: true,
        };
        assert!(save_to(&path, &s).is_ok());
        assert_eq!(load_from(&path), s);
        let _ = fs::remove_dir_all(&dir);
    }
}
