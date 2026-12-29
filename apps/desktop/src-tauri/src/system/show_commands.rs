//! Commands around `show_settings`: STRICT NDA mode, what the screens remember, and other
//! recording folders.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::Serialize;
use tauri::State;

use crate::cart::commands::{lock_engine, reopen_audio_device, SharedEngine};
use crate::cart::engine_bridge::DesktopEngine;
use crate::system::show_settings::{self, Items};
use crate::takes::recorder_bridge::StoragePathsDto;
use crate::{system::app_settings, takes::persistence_bridge};

/// A drive that is gone must not hold up the change to another one for longer.
const LAST_SAVE: Duration = Duration::from_secs(3);

/// The windows of this run keep nothing on the computer.
static PRIVATE: OnceLock<bool> = OnceLock::new();

/// From this start on. The windows ask before the first one opens. Tauri's test driver cannot
/// reach a private window, so there are none while it drives the app.
pub fn windows_are_private() -> bool {
    let driven = || std::env::var("TAURI_WEBVIEW_AUTOMATION").is_ok_and(|v| v == "true");
    *PRIVATE.get_or_init(|| app_settings::strict_nda() && !driven())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowItems {
    rev: u32,
    items: Items,
    /// Nothing was ever kept: the screen hands over what an older version left in it.
    first_time: bool,
}

#[tauri::command(async)]
pub fn get_window_items() -> WindowItems {
    let (rev, items, first_time) = show_settings::items();
    WindowItems {
        rev,
        items,
        first_time,
    }
}

/// `false`: the screen still shows another show's and has to load itself again.
#[tauri::command(async)]
pub fn keep_window_items(rev: u32, items: Items, from: String) -> bool {
    let taken = show_settings::keep_items(rev, items.clone());
    if taken {
        // The other windows have their own copy.
        crate::system::screen::tell("window-items", &ItemsNews { from, rev, items });
    }
    taken
}

#[derive(Serialize)]
struct ItemsNews {
    from: String,
    rev: u32,
    items: Items,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StrictNda {
    on: bool,
    /// The windows were opened before it was turned on.
    restart_due: bool,
    /// The recordings themselves are on this computer.
    on_this_computer: bool,
    /// Where the settings of the show are kept.
    folder: String,
}

fn strict_now(main: &str) -> StrictNda {
    let on = app_settings::strict_nda();
    let main = Path::new(main);
    StrictNda {
        on,
        restart_due: on && !windows_are_private(),
        on_this_computer: show_settings::is_on_this_computer(main),
        folder: main.join(".resonate").join("config").display().to_string(),
    }
}

#[tauri::command(async)]
pub fn get_strict_nda(engine: State<'_, SharedEngine>) -> Result<StrictNda, String> {
    let main = lock_engine(&engine)?.recorder_primary_dir();
    Ok(strict_now(&main))
}

#[tauri::command(async)]
pub fn set_strict_nda(engine: State<'_, SharedEngine>, on: bool) -> Result<StrictNda, String> {
    let (main, cart) = {
        let g = lock_engine(&engine)?;
        if g.is_recording() {
            return Err("Stop the take first".to_owned());
        }
        (g.recorder_primary_dir(), g.cart_setup())
    };
    if on && app_settings::load().primary_dir.is_none() {
        app_settings::update(|s| s.primary_dir = Some(main.clone()))?;
    }
    let (from, to) = (
        show_settings::config_dirs(),
        show_settings::config_dirs_if(on),
    );
    let from = from.first().filter(|_| on != app_settings::strict_nda());
    if let Some(from) = from {
        crate::playback::songs::copy_all(from, &to)?;
    }
    show_settings::set_strict(on, cart)?;
    if on {
        let config = rr_storage::resolve_current_exe_paths(None, false).config_dir;
        crate::system::error_log::forget(&config);
    }
    if let Some(from) = from.filter(|_| on) {
        crate::playback::songs::remove_all(from)?;
    }
    Ok(strict_now(&main))
}

#[tauri::command]
pub async fn set_storage_paths(
    engine: State<'_, SharedEngine>,
    primary_dir: String,
    backup_dir: Option<String>,
) -> Result<StoragePathsDto, String> {
    let shared = Arc::clone(&engine.0);
    let work = move || change_folders(&shared, primary_dir, backup_dir);
    let (paths, reopen) = tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| format!("change folders: {e}"))??;
    if let Some((input, output, rate)) = reopen {
        reopen_audio_device(Arc::clone(&engine.0), input, output, Some(rate)).await?;
    }
    Ok(paths)
}

/// Input, output and sample rate to open again with.
type Reopen = Option<(String, String, u32)>;

fn change_folders(
    engine: &Arc<Mutex<DesktopEngine>>,
    primary_dir: String,
    backup_dir: Option<String>,
) -> Result<(StoragePathsDto, Reopen), String> {
    let strict = app_settings::strict_nda();
    if strict {
        // The drive that goes away gets its show's latest names.
        crate::cart::cart_setup::save_now(engine);
        persistence_bridge::finish_saving(LAST_SAVE);
    }
    let mut g = crate::system::stay_alive::lock(engine);
    let paths = g.set_storage_paths(primary_dir, backup_dir)?;
    for id in std::mem::take(&mut g.recovered_takes) {
        crate::takes::take_verify::spawn_take_verification(Arc::clone(engine), id);
    }
    let mut reopen = None;
    if strict {
        let main = std::iter::once(&paths.primary_dir);
        let folders = main.chain(&paths.backup_dir).map(PathBuf::from).collect();
        let now = g.cart_setup();
        if let Some(cart) = show_settings::open_folder(folders, now) {
            g.restore_show(&cart);
            let a = &g.audio;
            reopen = a.live_active.then(|| {
                (
                    a.active_input_id.clone(),
                    a.active_output_id.clone(),
                    g.state.sample_rate,
                )
            });
        }
        g.state.show_rev = show_settings::rev();
        g.clear_banner(app_settings::BANNER);
        g.bump_state_rev();
    }
    drop(g);
    // Come back to the same drives after a restart.
    app_settings::update(|s| {
        s.primary_dir = Some(paths.primary_dir.clone());
        s.backup_dir.clone_from(&paths.backup_dir);
    })?;
    Ok((paths, reopen))
}
