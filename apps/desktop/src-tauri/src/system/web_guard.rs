//! The window's content runs in a process of its own (WebView2, WebKit). When that one dies the
//! recording goes on, but the screen stays empty and nobody can press STOP. So it is brought
//! back; the page then asks for the state of the cart and shows the take that rolls.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Builder, Manager, Webview, WebviewWindowBuilder, Wry};

use crate::cart::engine_bridge::DesktopEngine;
use crate::system::error_log::{note, note_error};
use crate::system::stay_alive::{lock, start};

pub const BANNER_WINDOW_BACK: &str = "WINDOW_BACK";
use crate::system::screen::MAIN;

/// What has died.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
enum Gone {
    /// The process that draws the page.
    Page,
    /// The one behind all windows: they are only shells now.
    Browser,
}

/// Comes back at once, but does not spin when it dies again and again.
#[derive(Default)]
pub struct Pace(Vec<Instant>);

impl Pace {
    pub fn wait(&mut self, now: Instant) -> Duration {
        self.0
            .retain(|t| now.saturating_duration_since(*t) < Duration::from_secs(60));
        self.0.push(now);
        match self.0.len() {
            0..=3 => Duration::from_millis(200),
            n => Duration::from_secs((n as u64).min(15)),
        }
    }
}

static BACK: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
static PACE: Mutex<Pace> = Mutex::new(Pace(Vec::new()));
/// The main window is being replaced. The program must not end because there is none.
static BUILDING: AtomicBool = AtomicBool::new(false);

pub fn is_building() -> bool {
    BUILDING.load(Ordering::Acquire)
}

/// `back` is told when the main window had to come back.
pub fn guard(builder: Builder<Wry>, back: impl Fn() + Send + Sync + 'static) -> Builder<Wry> {
    let _ = BACK.set(Box::new(back));
    #[cfg(target_os = "macos")]
    let builder =
        builder.on_web_content_process_terminate(|webview| bring_back(webview, Gone::Page));
    builder.plugin(
        tauri::plugin::Builder::<Wry>::new("web-guard")
            .on_webview_ready(|webview| watch(&webview))
            .build(),
    )
}

#[cfg(target_os = "linux")]
fn watch(webview: &Webview) {
    use webkit2gtk::WebViewExt;
    let mine = webview.clone();
    let _ = webview.with_webview(move |w| {
        w.inner()
            .connect_web_process_terminated(move |_, _| bring_back(&mine, Gone::Page));
    });
}

#[cfg(windows)]
fn watch(webview: &Webview) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    };
    let mine = webview.clone();
    let _ = webview.with_webview(move |w| {
        let handler = webview2_com::ProcessFailedEventHandler::create(Box::new(move |_, args| {
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            let known = args.is_some();
            if let Some(args) = args {
                // SAFETY: called by WebView2 on the window's thread, with its own arguments.
                unsafe { args.ProcessFailedKind(&mut kind)? };
            }
            match kind {
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => {
                    bring_back(&mine, Gone::Page);
                }
                // Also the value a kind that could not be read starts with.
                COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED if known => {
                    bring_back(&mine, Gone::Browser);
                }
                // Helpers (graphics, sound) are started again by WebView2 itself.
                _ => {}
            }
            Ok(())
        }));
        let mut token = 0;
        // SAFETY: on the window's thread, with a controller that lives as long as the window.
        let _ = unsafe {
            w.controller()
                .CoreWebView2()
                .and_then(|core| core.add_ProcessFailed(&handler, &mut token))
        };
    });
}

#[cfg(target_os = "macos")]
fn watch(_: &Webview) {}

fn bring_back(webview: &Webview, gone: Gone) {
    let label = webview.label().to_owned();
    note(&format!(
        "the content of window '{label}' has died ({gone:?})"
    ));
    let app = webview.app_handle().clone();
    let webview = webview.clone();
    let wait = PACE
        .lock()
        .map_or(Duration::from_secs(1), |mut p| p.wait(Instant::now()));
    // Never on the window's own thread: it has to come back out of the event first.
    start("window-back", move || {
        std::thread::sleep(wait);
        let done = match gone {
            Gone::Page => webview.reload(),
            Gone::Browser if label == MAIN => {
                BUILDING.store(true, Ordering::Release);
                let done = build_again(&app);
                BUILDING.store(false, Ordering::Release);
                done
            }
            // A pop-out is only closed: its key opens it again.
            Gone::Browser => app
                .get_webview_window(&label)
                .map_or(Ok(()), |w| w.destroy()),
        };
        if let Err(e) = done {
            note_error(&format!("window '{label}' did not come back"), e);
        }
        if label == MAIN {
            if let Some(back) = BACK.get() {
                back();
            }
        }
    });
}

/// A new main window in the place of the old one.
fn build_again(app: &AppHandle) -> tauri::Result<()> {
    let old = app.get_webview_window(MAIN);
    let place = old
        .as_ref()
        .and_then(|w| Some((w.outer_position().ok()?, w.inner_size().ok()?)));
    let full = old
        .as_ref()
        .is_some_and(|w| w.is_maximized().unwrap_or(false));
    if let Some(w) = old {
        w.destroy()?;
    }
    // The label is free once the old window is really gone.
    let end = Instant::now() + Duration::from_secs(5);
    while app.get_webview_window(MAIN).is_some() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    let config = app.config().app.windows.iter().find(|w| w.label == MAIN);
    let Some(config) = config.cloned() else {
        return Ok(());
    };
    let new = WebviewWindowBuilder::from_config(app, &config)?.build()?;
    if let Some((position, size)) = place {
        let _ = new.set_position(position);
        let _ = new.set_size(size);
    }
    if full {
        let _ = new.maximize();
    }
    Ok(())
}

/// Tell the operator that the window was gone, and that the take was not.
pub fn say_so(engine: &Mutex<DesktopEngine>) {
    let mut g = lock(engine);
    let text = if g.is_recording() {
        "THE WINDOW HAD TO START AGAIN. The take was not touched, it goes on"
    } else {
        "THE WINDOW HAD TO START AGAIN. No take was rolling"
    };
    g.push_banner("WARNING", BANNER_WINDOW_BACK, text);
    g.bump_state_rev();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_back_at_once_but_does_not_spin() {
        let mut p = Pace::default();
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        for s in 0..3 {
            assert!(p.wait(at(s)) < Duration::from_secs(1));
        }
        assert_eq!(p.wait(at(4)), Duration::from_secs(4));
        for s in 5..30 {
            p.wait(at(s));
        }
        assert_eq!(p.wait(at(31)), Duration::from_secs(15));
        assert!(p.wait(at(200)) < Duration::from_secs(1), "long ago");
    }
}
