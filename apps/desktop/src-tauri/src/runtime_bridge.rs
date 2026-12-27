//! Tauri v2 runtime environment (Portable / Installed / Strict NDA), silent update check (Q27/Q28),
//! and offline Whisper model catalog & 1-click downloader (Q53).

use crate::update_install::InstalledBy;
use rr_diagnostics::{check_for_update, find_installer, UpdateCheckResult, UpdateConfig};
use rr_storage::{
    download_whisper_model, list_whisper_models, remove_whisper_model, resolve_current_exe_paths,
    AppDataPaths, WhisperModelStatus,
};
use serde::{Deserialize, Serialize};

/// DTO summarizing active packaging/runtime mode for Settings UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeEnvDto {
    pub version: String,
    /// Name this build was published under, when it was.
    pub build: Option<String>,
    pub mode: String,
    pub uses_appdata: bool,
    pub data_dir: String,
    pub models_dir: String,
    pub portable_flag_path: String,
    pub zero_telemetry: bool,
}

/// DTO mirroring `WhisperModelStatus` in camelCase for the Settings UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WhisperModelDto {
    pub id: String,
    pub filename: String,
    pub display_name: String,
    pub language: String,
    pub approx_mb: u32,
    pub recommended_default: bool,
    pub description: String,
    pub download_url: String,
    pub installed: bool,
    pub local_path: String,
    pub actual_bytes: u64,
    pub sha256: Option<String>,
}

/// DTO summarizing the update check (Q27). Nothing is installed until the user confirms it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatusDto {
    pub status: String,
    pub current_version: String,
    pub latest_version: Option<String>,
    /// Name of the newer build.
    pub tag: Option<String>,
    /// Size of its installer, when this copy can install it by itself.
    pub install_bytes: Option<u64>,
    pub release_url: Option<String>,
    pub notes_summary: Option<String>,
    pub message: String,
}

impl From<WhisperModelStatus> for WhisperModelDto {
    fn from(m: WhisperModelStatus) -> Self {
        Self {
            id: m.id,
            filename: m.filename,
            display_name: m.display_name,
            language: m.language,
            approx_mb: m.approx_mb,
            recommended_default: m.recommended_default,
            description: m.description,
            download_url: m.download_url,
            installed: m.installed,
            local_path: m.local_path.display().to_string(),
            actual_bytes: m.actual_bytes,
            sha256: m.sha256,
        }
    }
}

/// The release this build was made for (set by the release workflow).
fn build_name() -> Option<String> {
    option_env!("RR_BUILD_TAG")
        .filter(|t| !t.is_empty())
        .map(|t| t.replace("__VERSION__", env!("CARGO_PKG_VERSION")))
}

pub fn build_runtime_env_dto(paths: &AppDataPaths) -> RuntimeEnvDto {
    RuntimeEnvDto {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        build: build_name(),
        mode: paths.mode.as_str().to_owned(),
        uses_appdata: paths.uses_appdata,
        data_dir: paths.root_dir.display().to_string(),
        models_dir: paths.models_dir.display().to_string(),
        portable_flag_path: paths.portable_flag_path.display().to_string(),
        zero_telemetry: true,
    }
}

/// `installed_by`: see `update_install`. `None` = only the download page can be opened.
pub fn map_update_result(
    res: UpdateCheckResult,
    installed_by: Option<InstalledBy>,
) -> UpdateStatusDto {
    match res {
        UpdateCheckResult::UpToDate {
            current_version,
            latest_version,
        } => UpdateStatusDto {
            status: "up_to_date".to_owned(),
            current_version,
            latest_version: Some(latest_version),
            tag: None,
            install_bytes: None,
            release_url: None,
            notes_summary: None,
            message: "This is the newest build.".to_owned(),
        },
        UpdateCheckResult::UpdateAvailable {
            current_version: current,
            release,
        } => UpdateStatusDto {
            status: "update_available".to_owned(),
            current_version: current.clone(),
            latest_version: Some(release.version.clone()),
            install_bytes: installed_by
                .and_then(|_| find_installer(&release))
                .map(|a| a.size_bytes),
            tag: Some(release.tag_name.clone()),
            release_url: Some(release.release_url.clone()),
            notes_summary: Some(release.notes_summary.clone()),
            message: format!(
                "Newer build: {} ({}). This is {current}.{}",
                release.tag_name,
                release.published_at.get(..10).unwrap_or_default(),
                match installed_by {
                    Some(_) if find_installer(&release).is_none() =>
                        " Its installer is not there yet: try again in half an hour.",
                    Some(InstalledBy::Msi) =>
                        " Windows will ask whether to uninstall the old one: answer YES.",
                    _ => "",
                }
            ),
        },
        UpdateCheckResult::OfflineSkipped { reason } => UpdateStatusDto {
            status: "offline_skipped".to_owned(),
            current_version: env!("CARGO_PKG_VERSION").to_owned(),
            latest_version: None,
            tag: None,
            install_bytes: None,
            release_url: None,
            notes_summary: None,
            message: format!("Could not check: {reason}."),
        },
        UpdateCheckResult::Disabled => UpdateStatusDto {
            status: "disabled".to_owned(),
            current_version: env!("CARGO_PKG_VERSION").to_owned(),
            latest_version: None,
            tag: None,
            install_bytes: None,
            release_url: None,
            notes_summary: None,
            message: "Update check disabled (air-gapped cart mode).".to_owned(),
        },
    }
}

#[tauri::command]
pub fn get_runtime_env() -> RuntimeEnvDto {
    build_runtime_env_dto(&resolve_current_exe_paths(None, false))
}

/// Asks the release page, or `endpoint_url`. Waits for the network.
pub(crate) fn look_for_update(endpoint_url: Option<String>) -> UpdateCheckResult {
    let mut cfg = UpdateConfig {
        build: build_name(),
        current_version: env!("CARGO_PKG_VERSION").to_owned(),
        ..UpdateConfig::default()
    };
    if let Some(url) = endpoint_url.filter(|u| !u.trim().is_empty()) {
        cfg.endpoint_url = url;
    }
    check_for_update(&cfg)
}

#[tauri::command]
pub async fn check_for_updates(
    enabled: Option<bool>,
    endpoint_url: Option<String>,
) -> Result<UpdateStatusDto, String> {
    // The network may take its time: never on the window's thread.
    tauri::async_runtime::spawn_blocking(move || {
        let found = if enabled.unwrap_or(true) {
            look_for_update(endpoint_url)
        } else {
            UpdateCheckResult::Disabled
        };
        map_update_result(found, crate::update_install::installed_by())
    })
    .await
    .map_err(|e| format!("update check join error: {e}"))
}

/// Open the page a newer build was found on in the computer's browser. Only this app's own
/// release pages: the address comes from the network.
#[tauri::command(async)]
pub fn open_release_page(url: String) -> Result<(), String> {
    const PAGES: &str = "https://github.com/MalcolmWegg/resonate-recorder/releases";
    let plain = |c: char| c.is_ascii_alphanumeric() || "/.-_:".contains(c);
    if !url.starts_with(PAGES) || !url.chars().all(plain) {
        return Err("that is not a release page of Resonate Recorder".to_owned());
    }
    let (program, first): (&str, &[&str]) = if cfg!(target_os = "windows") {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else if cfg!(target_os = "macos") {
        ("open", &[])
    } else {
        ("xdg-open", &[])
    };
    std::process::Command::new(program)
        .args(first)
        .arg(&url)
        .spawn()
        .map(drop)
        .map_err(|e| format!("the browser did not open: {e}"))
}

#[tauri::command]
pub fn get_whisper_models() -> Result<Vec<WhisperModelDto>, String> {
    let paths = resolve_current_exe_paths(None, false);
    Ok(list_whisper_models(&paths.models_dir)
        .into_iter()
        .map(WhisperModelDto::from)
        .collect())
}

#[tauri::command]
pub async fn install_whisper_model(
    model_id: String,
    custom_url: Option<String>,
    expected_sha256: Option<String>,
) -> Result<WhisperModelDto, String> {
    let paths = resolve_current_exe_paths(None, false);
    // Hundreds of megabytes: never on the window's thread.
    tauri::async_runtime::spawn_blocking(move || {
        download_whisper_model(
            &paths.models_dir,
            &model_id,
            custom_url.as_deref(),
            expected_sha256.as_deref(),
        )
        .map(WhisperModelDto::from)
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("model download join error: {e}"))?
}

#[tauri::command]
pub fn delete_whisper_model(model_id: String) -> Result<bool, String> {
    let paths = resolve_current_exe_paths(None, false);
    remove_whisper_model(&paths.models_dir, &model_id).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rr_storage::resolve_runtime_paths;

    #[test]
    fn runtime_env_and_update_status_mapping() {
        let paths = resolve_runtime_paths(std::path::Path::new("/tmp"), None, false);
        let env = build_runtime_env_dto(&paths);
        assert!(env.zero_telemetry);
        assert_eq!(env.version, env!("CARGO_PKG_VERSION"));

        let disabled = map_update_result(UpdateCheckResult::Disabled, None);
        assert_eq!(disabled.status, "disabled");
    }

    #[test]
    fn offers_to_install_only_what_this_copy_can_install() {
        let found = |digest: &str| {
            UpdateCheckResult::UpdateAvailable {
            current_version: "v0.1.5".to_owned(),
            release: rr_diagnostics::parse_release_json(&format!(
                r#"{{"tag_name":"v0.1.6","published_at":"2026-12-24T10:00:00Z","assets":[
                {{"name":"R_x64-setup.exe","browser_download_url":"https://x","size":9{digest}}}]}}"#
            ))
            .expect("release"),
        }
        };
        let digest = format!(r#","digest":"sha256:{}""#, "a".repeat(64));
        let own = map_update_result(found(&digest), Some(InstalledBy::Setup));
        assert_eq!(
            (own.tag.as_deref(), own.install_bytes),
            (Some("v0.1.6"), Some(9))
        );
        assert!(!own.message.contains("not there yet"));
        let portable = map_update_result(found(&digest), None);
        assert_eq!(portable.install_bytes, None);
        assert!(!portable.message.contains("not there yet"));
        let msi = map_update_result(found(&digest), Some(InstalledBy::Msi));
        assert_eq!(msi.install_bytes, Some(9));
        assert!(msi.message.ends_with("answer YES."), "{}", msi.message);
        for kind in [InstalledBy::Setup, InstalledBy::Msi] {
            let early = map_update_result(found(""), Some(kind));
            assert_eq!(early.install_bytes, None);
            assert!(early.message.contains("not there yet"), "{}", early.message);
        }
    }
}
