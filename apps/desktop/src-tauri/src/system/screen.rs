//! How the recorder reaches its windows. They may belong to this program or to another one
//! (`two_programs`), so the recorder's code never holds a window: it only leaves word here.

use std::sync::OnceLock;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::takes::roll_again::Rolls;

pub const MAIN: &str = "main";

pub trait Screen: Send + Sync {
    /// Send an event to all windows. Never waits for them.
    fn tell(&self, event: &str, json: String);
    /// Bring the main window to the front.
    fn front(&self);
    /// Close the app the usual way.
    fn close(&self) -> Result<(), String>;
    /// Said again and again: does a take roll, and who began it.
    fn rolls(&self, _: Rolls) {}
    /// The main window as Windows knows it, for questions Windows itself asks. 0 = not known.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn owner(&self) -> isize;
}

static SCREEN: OnceLock<Box<dyn Screen>> = OnceLock::new();

/// Once, before anything is told. Tests have no screen.
pub fn install(screen: impl Screen + 'static) {
    let _ = SCREEN.set(Box::new(screen));
}

pub fn tell<T: Serialize + ?Sized>(event: &str, what: &T) {
    if let (Some(s), Ok(json)) = (SCREEN.get(), serde_json::to_string(what)) {
        s.tell(event, json);
    }
}

pub fn rolls(who: Rolls) {
    if let Some(s) = SCREEN.get() {
        s.rolls(who);
    }
}

pub fn front() {
    if let Some(s) = SCREEN.get() {
        s.front();
    }
}

pub fn close() -> Result<(), String> {
    SCREEN.get().map_or(Ok(()), |s| s.close())
}

#[cfg(windows)]
pub fn owner() -> isize {
    SCREEN.get().map_or(0, |s| s.owner())
}

/// The windows of this program.
pub struct Here(pub AppHandle);

impl Screen for Here {
    fn tell(&self, event: &str, json: String) {
        let _ = self.0.emit_str(event, json);
    }

    fn front(&self) {
        bring_to_front(&self.0);
    }

    fn close(&self) -> Result<(), String> {
        match self.0.get_webview_window(MAIN) {
            // The usual way out, with everything that belongs to it.
            Some(main) => main.close().map_err(|e| format!("close the app now: {e}")),
            None => {
                self.0.exit(0);
                Ok(())
            }
        }
    }

    fn owner(&self) -> isize {
        handle_of(&self.0)
    }
}

pub fn bring_to_front(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

#[cfg(windows)]
pub fn handle_of(app: &AppHandle) -> isize {
    let main = app.get_webview_window(MAIN);
    main.and_then(|w| w.hwnd().ok()).map_or(0, |h| h.0 as isize)
}
#[cfg(not(windows))]
pub fn handle_of(_: &AppHandle) -> isize {
    0
}

/// Close every window but the main one, which is closing.
pub fn close_pop_outs(app: &AppHandle) {
    for (label, pop_out) in app.webview_windows() {
        if label != MAIN {
            let _ = pop_out.destroy();
        }
    }
}
