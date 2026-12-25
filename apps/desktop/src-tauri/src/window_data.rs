//! Where the windows keep what they remember, and how it goes away in STRICT NDA mode.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rr_storage::{AppDataPaths, RuntimeMode};

/// How long an older window may take to end before its data stays until the next start.
const PATIENCE: Duration = Duration::from_secs(120);

/// Portable: what the window itself remembers (layout, cue points, ink on the sides) goes into
/// the app's folder too. WebView2 would leave it on the computer. Call it before any window.
/// In STRICT NDA mode what earlier windows have left there goes; the new ones leave nothing.
pub fn place_window_data(paths: &AppDataPaths) {
    let usual = window_data_dir(paths);
    if !crate::show_commands::windows_are_private() {
        if let Some(dir) = usual {
            std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", dir);
        }
        return;
    }
    let old: Vec<PathBuf> = usual
        .into_iter()
        .chain(left_by_windows(&paths.root_dir))
        .collect();
    if cfg!(windows) {
        // A folder of their own, or the new windows would hold on to the old data themselves.
        let own = old.first().map(|dir| private_dir(dir));
        if let Some(dir) = own.filter(|d| std::fs::create_dir_all(d).is_ok()) {
            std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", dir);
        }
    }
    forget(old, PATIENCE);
}

fn private_dir(usual: &Path) -> PathBuf {
    let mut name = usual.as_os_str().to_owned();
    name.push(".nda");
    PathBuf::from(name)
}

/// Windows refuses to delete what a window that is still ending has open: ask again until it
/// is gone, without holding up the start.
fn forget(dirs: Vec<PathBuf>, patience: Duration) {
    let still_there = |dirs: &mut Vec<PathBuf>| {
        dirs.retain(|d| std::fs::remove_dir_all(d).is_err() && d.exists());
        !dirs.is_empty()
    };
    let mut dirs = dirs;
    if !still_there(&mut dirs) {
        return;
    }
    let again = move || {
        let end = Instant::now() + patience;
        while still_there(&mut dirs) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(250));
        }
        for dir in dirs {
            eprintln!(
                "resonate-desktop: STRICT NDA: cannot remove {}",
                dir.display()
            );
        }
    };
    if let Err(e) = std::thread::Builder::new()
        .name("nda-clean".to_owned())
        .spawn(again)
    {
        eprintln!("resonate-desktop: STRICT NDA clean-up: {e}");
    }
}

/// Where the system keeps the windows' data. It is named after the app, next to its own folder.
fn left_by_windows(root: &Path) -> Vec<PathBuf> {
    const ID: &str = "ca.resonateproductions.recorder";
    if cfg!(target_os = "macos") {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let library = home.map(|h| h.join("Library"));
        let dirs = library.map(|l| [l.join("WebKit").join(ID), l.join("Caches").join(ID)]);
        return dirs.into_iter().flatten().collect();
    }
    root.parent().map(|p| p.join(ID)).into_iter().collect()
}

/// `None` = leave it to the system: not portable, or a drive that cannot be written. WebView2
/// does not open a window at all if it cannot write there.
fn window_data_dir(paths: &AppDataPaths) -> Option<PathBuf> {
    if !cfg!(any(windows, test)) || paths.mode != RuntimeMode::Portable {
        return None;
    }
    let dir = paths.root_dir.join("window");
    let probe = dir.join("write-test");
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::write(&probe, b"ok").ok()?;
    let _ = std::fs::remove_file(probe);
    Some(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rr_storage::resolve_runtime_paths;

    #[test]
    fn a_portable_copy_keeps_the_window_data_beside_the_app() {
        let app = std::env::temp_dir().join(format!("rr-window-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&app);
        std::fs::create_dir_all(&app).expect("folder");
        assert_eq!(
            window_data_dir(&resolve_runtime_paths(&app, None, false)),
            None
        );
        std::fs::write(app.join(rr_storage::PORTABLE_FLAG_FILENAME), "").expect("flag");
        let paths = resolve_runtime_paths(&app, None, false);
        let dir = window_data_dir(&paths).expect("portable");
        assert!(dir.starts_with(&app) && dir.is_dir());
        // A drive that cannot be written: the window still has to open.
        std::fs::remove_dir_all(&paths.root_dir).expect("clean");
        std::fs::write(&paths.root_dir, "in the way").expect("file");
        assert_eq!(window_data_dir(&paths), None);
        let _ = std::fs::remove_dir_all(&app);
    }

    #[cfg(unix)]
    #[test]
    fn window_data_that_is_still_in_use_goes_as_soon_as_it_can() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("rr-nda-{}", std::process::id()));
        let held = dir.join("held");
        std::fs::create_dir_all(&held).expect("folder");
        std::fs::write(held.join("names"), "x").expect("file");
        let allow = |mode| std::fs::set_permissions(&held, std::fs::Permissions::from_mode(mode));
        allow(0o555).expect("held");
        forget(vec![dir.clone()], Duration::from_secs(20));
        assert!(held.join("names").exists(), "refused at first");
        allow(0o755).expect("free");
        let end = Instant::now() + Duration::from_secs(10);
        while dir.exists() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!dir.exists());
    }

    #[test]
    fn private_windows_have_a_folder_beside_the_usual_one() {
        let usual = Path::new("a").join("ca.resonateproductions.recorder");
        assert_eq!(
            private_dir(&usual),
            Path::new("a").join("ca.resonateproductions.recorder.nda")
        );
    }
}
