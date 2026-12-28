//! Portable USB runtime layout (`portable.flag`), Installed OS paths, and the Q54 Strict
//! Studio NDA zero-AppData mode.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Presence of this marker file next to the executable activates zero-install Portable mode.
pub const PORTABLE_FLAG_FILENAME: &str = "portable.flag";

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

/// Resolved directories the app uses while it runs.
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
