//! Installs a newer build after the user has confirmed it, never while recording: download,
//! check, hand over to the Windows installer, close. The installer opens the app again.

use std::path::{Path, PathBuf};

use rr_diagnostics::{download_installer, find_installer, UpdateCheckResult};
use rr_storage::{resolve_current_exe_paths, RuntimeMode};
use tauri::State;

use crate::cart::commands::{lock_engine, SharedEngine};

/// False = this copy cannot replace itself: portable, not Windows, or never installed.
pub fn is_installed() -> bool {
    let portable = resolve_current_exe_paths(None, false).mode == RuntimeMode::Portable;
    let exe = std::env::current_exe().ok();
    let folder = exe.as_deref().and_then(Path::parent);
    cfg!(windows) && !portable && folder.is_some_and(installed_in)
}

/// Each installer leaves its own way to uninstall beside the app. The second one is that of the
/// MSI of older builds; the setup program removes such a copy (`windows/hooks.nsh`).
fn installed_in(app_dir: &Path) -> bool {
    let uninstall = ["uninstall.exe", "Uninstall Resonate Recorder.lnk"];
    uninstall.iter().any(|f| app_dir.join(f).is_file())
}

/// Fetch the installer of `tag`, the build the user has seen and confirmed.
fn fetch(tag: &str) -> Result<PathBuf, String> {
    let release = match crate::system::runtime_bridge::look_for_update(None) {
        UpdateCheckResult::UpdateAvailable { release, .. } => release,
        UpdateCheckResult::OfflineSkipped { reason } => return Err(reason),
        _ => return Err("there is no newer build any more".to_owned()),
    };
    if release.tag_name != tag {
        return Err(format!(
            "{} has come out since. Check again",
            release.tag_name
        ));
    }
    let asset = find_installer(&release).ok_or("its installer is not there yet")?;
    download_installer(
        asset,
        &std::env::temp_dir().join("resonate-recorder-update"),
    )
}

#[tauri::command]
pub async fn install_update(engine: State<'_, SharedEngine>, tag: String) -> Result<(), String> {
    if !is_installed() {
        return Err("this copy was not installed with an installer".to_owned());
    }
    lock_engine(&engine)?.check_ui_close()?;
    let file = tauri::async_runtime::spawn_blocking(move || fetch(&tag))
        .await
        .map_err(|e| format!("the download stopped: {e}"))??;
    {
        // From here to the end nobody can start a take, not even by remote control.
        let mut guard = lock_engine(&engine)?;
        guard.check_ui_close()?;
        guard.installing_update = true;
    }
    // Windows may ask for permission first. This waits for the answer.
    let started = tauri::async_runtime::spawn_blocking(move || run_installer(&file))
        .await
        .map_err(|e| format!("the installer did not start: {e}"))
        .and_then(|r| r);
    if let Err(e) = started {
        lock_engine(&engine)?.installing_update = false;
        return Err(e);
    }
    crate::system::screen::close()
}

/// Small progress window, no questions, open the app at the end.
#[cfg(windows)]
const QUIETLY: &str = "/P /R /UPDATE";

/// An installer needs more rights than the app has. Only the Windows shell can ask for them.
#[cfg(windows)]
fn run_installer(file: &Path) -> Result<(), String> {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (verb, program, args) = (wide("open"), wide(&file.to_string_lossy()), wide(QUIETLY));
    // SAFETY: the three texts end in a zero and live until the call is back; the rest may be null.
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            program.as_ptr(),
            args.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as usize;
    match code {
        33.. => Ok(()),
        5 => Err("Windows was not allowed to install it".to_owned()),
        _ => Err(format!("the installer did not start (code {code})")),
    }
}

#[cfg(not(windows))]
fn run_installer(_: &Path) -> Result<(), String> {
    Err("only the Windows app can install updates".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_whether_it_was_installed() {
        let dir = std::env::temp_dir().join(format!("rr-kind-{}", std::process::id()));
        for file in ["uninstall.exe", "Uninstall Resonate Recorder.lnk"] {
            std::fs::create_dir_all(&dir).expect("folder");
            assert!(!installed_in(&dir));
            std::fs::write(dir.join(file), "").expect("write");
            assert!(installed_in(&dir), "{file}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
