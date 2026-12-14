//! Portable USB runtime layout (`portable.flag`), Installed OS paths, Q54 Strict Studio NDA
//! zero-AppData mode, and Q59 `resonate-profile.json` atomic export/import.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Result, StorageError};

/// Presence of this marker file next to the executable activates zero-install Portable mode.
pub const PORTABLE_FLAG_FILENAME: &str = "portable.flag";
/// Portable cart profile filename (Q59).
pub const PROFILE_FILENAME: &str = "resonate-profile.json";
/// Helper documentation written into portable bundles.
pub const PORTABLE_README_FILENAME: &str = "README-PORTABLE.txt";

/// Active storage location policy for application config, cache, and offline Whisper models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeMode {
    /// Zero-install USB stick / folder mode triggered by `portable.flag` beside the executable.
    Portable,
    /// Standard OS installation using user local AppData / XDG data directory.
    Installed,
    /// Q54 Strict Studio NDA mode: all project scripts, transcripts, and models live strictly
    /// inside the removable project folder with zero Windows AppData leftovers.
    StrictNda,
}

impl RuntimeMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Portable => "portable",
            Self::Installed => "installed",
            Self::StrictNda => "strict_nda",
        }
    }
}

/// Resolved directories used by the desktop shell and daemon at runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppDataPaths {
    pub mode: RuntimeMode,
    pub root_dir: PathBuf,
    pub config_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub models_dir: PathBuf,
    pub profiles_dir: PathBuf,
    pub portable_flag_path: PathBuf,
    pub uses_appdata: bool,
}

impl AppDataPaths {
    /// Create all runtime directories needed by this layout.
    pub fn ensure_dirs(&self) -> Result<()> {
        for dir in [
            &self.root_dir,
            &self.config_dir,
            &self.cache_dir,
            &self.models_dir,
            &self.profiles_dir,
        ] {
            fs::create_dir_all(dir)?;
        }
        Ok(())
    }
}

/// Resolve runtime paths honoring Q54 Strict NDA > `portable.flag` > standard OS AppData.
pub fn resolve_runtime_paths(
    exe_dir: &Path,
    project_dir: Option<&Path>,
    strict_nda: bool,
) -> AppDataPaths {
    let portable_flag_path = exe_dir.join(PORTABLE_FLAG_FILENAME);

    if strict_nda {
        if let Some(project) = project_dir {
            let root = project.join(".resonate");
            return build_paths(RuntimeMode::StrictNda, root, portable_flag_path, false);
        }
    }

    if portable_flag_path.is_file() {
        let root = exe_dir.join("resonate-data");
        return build_paths(RuntimeMode::Portable, root, portable_flag_path, false);
    }

    let root = default_os_data_root();
    build_paths(RuntimeMode::Installed, root, portable_flag_path, true)
}

/// Resolve paths for the currently running executable.
pub fn resolve_current_exe_paths(project_dir: Option<&Path>, strict_nda: bool) -> AppDataPaths {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    resolve_runtime_paths(&exe_dir, project_dir, strict_nda)
}

/// Initialize a zero-install portable bundle folder containing `portable.flag`,
/// `README-PORTABLE.txt`, and portable data subdirectories.
pub fn init_portable_bundle_dir(bundle_root: &Path, version: &str) -> Result<AppDataPaths> {
    fs::create_dir_all(bundle_root)?;
    let flag_path = bundle_root.join(PORTABLE_FLAG_FILENAME);
    fs::write(
        &flag_path,
        format!(
            "Resonate Recorder Portable Mode Marker (v{version})\n\
             Keep this file beside ResonateRecorder.exe to store all settings, cache,\n\
             profiles, and offline Whisper models inside ./resonate-data/ (zero AppData writes).\n"
        ),
    )?;

    let readme_path = bundle_root.join(PORTABLE_README_FILENAME);
    fs::write(
        &readme_path,
        format!(
            "Resonate Recorder v{version} — Portable Windows Cart Edition\n\
             ===========================================================\n\n\
             1. Keep portable.flag beside ResonateRecorder.exe.\n\
             2. All settings, profiles, cache, and downloaded Whisper models stay inside\n\
                ./resonate-data/ — nothing is written to Windows AppData or the Registry.\n\
             3. Project audio, project.json, SQLite Take Log, and audit.jsonl remain on your\n\
                Primary / Backup shoot drives for 5-second spare-laptop swaps.\n\
             4. Verify archive integrity with SHA256SUMS.txt before deploying to a set cart.\n"
        ),
    )?;

    let paths = resolve_runtime_paths(bundle_root, None, false);
    paths.ensure_dirs()?;
    Ok(paths)
}

/// Validate that `raw_json` is a JSON object and atomically write it to `path` (Q59).
pub fn save_profile_json(path: &Path, raw_json: &str) -> Result<()> {
    let value: serde_json::Value = serde_json::from_str(raw_json)?;
    if !value.is_object() {
        return Err(StorageError::InvalidConfig(
            "resonate-profile.json must be a JSON object".to_owned(),
        ));
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let pretty = serde_json::to_string_pretty(&value)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, pretty.as_bytes())?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Load and validate a `resonate-profile.json` file (Q59).
pub fn load_profile_json(path: &Path) -> Result<String> {
    let raw = fs::read_to_string(path)?;
    let value: serde_json::Value = serde_json::from_str(&raw)?;
    if !value.is_object() {
        return Err(StorageError::InvalidConfig(
            "resonate-profile.json must contain a JSON object".to_owned(),
        ));
    }
    Ok(raw)
}

fn build_paths(
    mode: RuntimeMode,
    root_dir: PathBuf,
    portable_flag_path: PathBuf,
    uses_appdata: bool,
) -> AppDataPaths {
    let config_dir = root_dir.join("config");
    let cache_dir = root_dir.join("cache");
    let models_dir = root_dir.join("models").join("whisper");
    let profiles_dir = root_dir.join("profiles");
    AppDataPaths {
        mode,
        root_dir,
        config_dir,
        cache_dir,
        models_dir,
        profiles_dir,
        portable_flag_path,
        uses_appdata,
    }
}

fn default_os_data_root() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            if !local.is_empty() {
                return PathBuf::from(local).join("ResonateRecorder");
            }
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            if !profile.is_empty() {
                return PathBuf::from(profile)
                    .join("AppData")
                    .join("Local")
                    .join("ResonateRecorder");
            }
        }
        PathBuf::from("ResonateRecorder")
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            if !xdg.is_empty() {
                return PathBuf::from(xdg).join("resonate-recorder");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.is_empty() {
                return PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join("resonate-recorder");
            }
        }
        PathBuf::from(".resonate-recorder")
    }
}
