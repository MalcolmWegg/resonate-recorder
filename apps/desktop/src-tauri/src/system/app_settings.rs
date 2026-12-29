//! Persisted desktop preferences that must survive a restart: the selected audio interface
//! (so a cart never comes back up silently with no input) and the LAN Companion opt-in.
//! Stored as `desktop-settings.json` in the runtime config dir (next to the app in portable
//! mode, per-user AppData otherwise).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use crate::system::safe_file::{self, older};
use crate::system::show_settings;
use crate::timecode::tc_settings::TcSettings;

/// Something is wrong with the settings since the start.
pub const BANNER: &str = "SETTINGS";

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
    /// Which drive was behind each recording folder (`drive_identity`).
    pub drives: crate::drives::drive_identity::Drives,
    /// LAN Companion / Stream Deck HTTP server — off unless the operator turns it on.
    pub companion_enabled: bool,
    /// Let devices on the LAN view sides / status and pin cues without the PIN.
    /// REC / STOP / slate still need it. Off unless the operator turns it on.
    pub companion_view_without_pin: bool,
    /// Format, tracks, patching and output routing (`None` = never saved yet).
    pub cart: Option<crate::cart::cart_setup::CartSetup>,
    /// The Always-Record safety tape (`None` = never set up).
    pub always_record: Option<crate::takes::always_record_bridge::AlwaysRecordConfigDto>,
    /// Timecode mode, user bits and the running clock.
    pub tc: TcSettings,
    /// Recorder and windows as two programs, as versions up to 0.2.0-dev.23 kept it. They wrote
    /// "off" also when nobody had chosen, so only "on" says something.
    pub separate_recorder: bool,
    /// The same as chosen by the operator, from the next start on. `None` = never chosen
    /// (`two_programs::chosen`).
    pub recorder_apart: Option<bool>,
    /// The cart is kept on the recording drive instead of here (`show_settings`).
    pub strict_nda: bool,
    /// OSC, MIDI controller, footswitches (`bridges`). All off until turned on.
    pub bridges: crate::remote::bridges::BridgeSettings,
    /// Where takes, songs, click and thumper are played.
    pub play_to: crate::playback::play_out::PlayTo,
    /// When takes are listened to for trouble.
    pub take_check: crate::takes::take_listen::When,
    /// A full copy after each take.
    pub third: crate::drives::third_copy::Place,
}

fn read(path: &Path) -> Option<AppSettings> {
    safe_file::read(path)
}

pub fn settings_path() -> PathBuf {
    rr_storage::resolve_current_exe_paths(None, false)
        .config_dir
        .join(SETTINGS_FILE)
}

/// The settings file as it is on this computer. In STRICT NDA mode it has no cart.
pub fn load_from(path: &Path) -> AppSettings {
    safe_file::read_either(path).unwrap_or_default()
}

/// What to tell the operator when the settings could not be read. `None` = all is well.
fn problem_with(path: &Path) -> Option<&'static str> {
    if read(path).is_some() {
        None
    } else if read(&older(path)).is_some() {
        Some("SETTINGS FILE DAMAGED — the copy from one save earlier is used. Check folders and tracks before you roll")
    } else if safe_file::is_there(path) {
        Some("SETTINGS FILE DAMAGED — default folder, no backup, no interface. Set them again before you roll")
    } else {
        None
    }
}

pub fn problem() -> Option<String> {
    let own = problem_with(&settings_path()).map(str::to_owned);
    own.or_else(show_settings::problem)
}

/// Put the good copy in the place of a damaged file, so that there are two again.
fn mend_at(path: &Path) {
    if let (None, Some(good)) = (read(path), read(&older(path))) {
        let _ = safe_file::save(path, &good);
    }
}

/// At the start, after [`problem`] was asked for.
pub fn mend() {
    let _guard = lock();
    mend_at(&settings_path());
}

pub fn save_error() -> Option<String> {
    let own = SAVE_ERROR.lock().ok().and_then(|e| e.clone());
    own.or_else(show_settings::error)
}

/// Nobody else changes the settings while this is held.
pub fn lock() -> MutexGuard<'static, ()> {
    UPDATE_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Is the cart kept on the recording drive (`show_settings`)?
pub fn strict_nda() -> bool {
    load_from(&settings_path()).strict_nda
}

/// All settings, wherever they are kept.
pub fn load() -> AppSettings {
    let mut s = load_from(&settings_path());
    if s.strict_nda {
        s.cart = show_settings::cart();
    }
    s
}

/// Load, modify and save the settings.
pub fn update(f: impl FnOnce(&mut AppSettings)) -> Result<(), String> {
    let _guard = lock();
    let path = settings_path();
    let mut s = load();
    f(&mut s);
    if s.strict_nda {
        show_settings::keep_cart(s.cart.take());
        if read(&path).as_ref() == Some(&s) {
            return Ok(());
        }
    }
    let res = safe_file::save(&path, &s);
    if let Ok(mut e) = SAVE_ERROR.lock() {
        *e = res.as_ref().err().cloned();
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::safe_file::save as save_to;
    use std::fs;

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
            drives: [(
                PathBuf::from("/m/a"),
                crate::drives::drive_identity::Drive {
                    id: "1A2B".into(),
                    label: "DIT".into(),
                },
            )]
            .into(),
            take_check: crate::takes::take_listen::When::Rolling,
            third: crate::drives::third_copy::Place {
                dir: "/media/nas".into(),
                id: "abc".into(),
            },
            companion_enabled: true,
            companion_view_without_pin: true,
            cart: Some(crate::cart::cart_setup::CartSetup::default()),
            always_record: Some(crate::takes::always_record_bridge::AlwaysRecordConfigDto {
                enabled: true,
                target_dir: "/media/scratch".into(),
                ..Default::default()
            }),
            tc: TcSettings {
                mode: crate::timecode::tc_settings::TcMode::FreeRun,
                saved: Some(crate::timecode::tc_settings::SavedTc {
                    tc_us: 86_486_000_000,
                    unix_us: 1_798_000_000_000_000,
                    fps: "23.976".into(),
                    from_ltc: false,
                }),
                ..TcSettings::default()
            },
            separate_recorder: true,
            recorder_apart: Some(true),
            strict_nda: true,
            bridges: crate::remote::bridges::BridgeSettings::default(),
            play_to: crate::playback::play_out::PlayTo {
                songs: true,
                songs_pair: 9,
                ..Default::default()
            },
        };
        assert!(save_to(&path, &s).is_ok());
        assert_eq!(load_from(&path), s);
        let _ = fs::remove_dir_all(&dir);
    }
}
