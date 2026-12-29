//! The windows' side: shows the page, passes on what it asks for, and brings the recorder back
//! if that one has crashed.

use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tauri::ipc::{Invoke, InvokeBody, InvokeError, InvokeResolver, InvokeResponseBody};
use tauri::{AppHandle, Emitter, Manager, Wry};

use super::outbox::Outbox;
use super::wire::{self, Frame, Head};
use super::{pipes, AGAIN_ENV};
use crate::system::error_log::{self, note, note_error};
use crate::takes::roll_again::{now_ms, Crash, Rolls};
use crate::{system::screen, system::web_guard, window_commands, window_context, WINDOW_COMMANDS};

/// So many crashes shortly after each other: starting it again does not help.
const GIVE_UP: u32 = 5;
/// It ran for so long: the next crash counts as the first one.
const RAN_WELL: Duration = Duration::from_secs(120);

/// The commands the recorder has not answered yet.
#[derive(Default)]
struct Asked {
    last: AtomicU64,
    open: Mutex<HashMap<u64, InvokeResolver<Wry>>>,
}

impl Asked {
    /// Pass a command on to the recorder.
    fn ask(&self, out: &Outbox, invoke: Invoke) {
        let id = self.last.fetch_add(1, Ordering::Relaxed);
        let m = &invoke.message;
        let (raw, body) = match m.payload() {
            InvokeBody::Json(v) => (false, v.to_string().into_bytes()),
            InvokeBody::Raw(b) => (true, b.clone()),
        };
        let headers = m.headers().iter();
        let headers = headers.filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.into())));
        let head = Head::Call {
            id,
            cmd: m.command().to_owned(),
            headers: headers.collect(),
            raw,
        };
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        open.insert(id, invoke.resolver);
        drop(open);
        out.push(Frame { head, body });
    }

    fn answered(&self, id: u64, ok: bool, raw: bool, body: Vec<u8>) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let asked = open.remove(&id);
        drop(open);
        let Some(asked) = asked else { return };
        if ok && raw {
            return asked.respond(Ok(InvokeResponseBody::Raw(body)));
        }
        let text = String::from_utf8_lossy(&body).into_owned();
        if ok {
            asked.respond(Ok(InvokeResponseBody::Json(text)));
        } else {
            let why = serde_json::from_str(&text).unwrap_or(serde_json::Value::String(text));
            asked.invoke_error(InvokeError(why));
        }
    }
}

pub fn run() {
    let (from, to) = match pipes::take() {
        Ok(both) => both,
        Err(e) => return note_error("the window has no recorder", e),
    };
    let out = Arc::new(Outbox::default());
    let sender = Arc::clone(&out);
    std::thread::spawn(move || sender.pour(to));
    let asked = Arc::new(Asked::default());
    let (at_back, at_close, at_ask) = (Arc::clone(&out), Arc::clone(&out), Arc::clone(&out));
    let asking = Arc::clone(&asked);
    let builder = web_guard::guard(tauri::Builder::default(), move || {
        at_back.push(Head::PageBack);
    })
    .setup(move |app| {
        let app = app.handle().clone();
        out.push(Head::Hello {
            owner: screen::handle_of(&app),
        });
        std::thread::spawn(move || listen(&app, from, &asked));
        Ok(())
    })
    .on_window_event(move |window, event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            // A pop-out may close at any time. The main window asks the recorder first.
            if window.label() == screen::MAIN {
                api.prevent_close();
                at_close.push(Head::MayIClose);
            }
        }
    })
    .invoke_handler(move |invoke| {
        if WINDOW_COMMANDS.contains(&invoke.message.command()) {
            return window_commands(invoke);
        }
        asking.ask(&at_ask, invoke);
        true
    });
    match builder.build(window_context()) {
        Ok(app) => app.run(|_, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = &event {
                if web_guard::is_building() {
                    api.prevent_exit();
                }
            }
        }),
        Err(err) => note_error("the window cannot run", err),
    }
}

/// Do what the recorder says until it is gone.
fn listen(app: &AppHandle, mut from: std::fs::File, asked: &Asked) {
    let started = Instant::now();
    let mut rolled = Rolls::No;
    let ended = loop {
        let Ok(Some(Frame { head, body })) = wire::read(&mut from) else {
            break false;
        };
        match head {
            Head::Answer { id, ok, raw } => asked.answered(id, ok, raw, body),
            Head::Event { name } => {
                if let Ok(json) = String::from_utf8(body) {
                    let _ = app.emit_str(&name, json);
                }
            }
            Head::Front => screen::bring_to_front(app),
            Head::Close => {
                if let Some(main) = app.get_webview_window(screen::MAIN) {
                    let _ = main.close();
                }
            }
            Head::Rolls { who } => rolled = who,
            Head::End => break true,
            _ => {}
        }
    };
    if !ended {
        note("the recorder is gone");
        start_recorder_again(started.elapsed(), rolled);
    }
    error_log::finish(Duration::from_secs(1));
    app.exit(0);
}

fn start_recorder_again(ran: Duration, rolled: Rolls) {
    let at = now_ms();
    let before = std::env::var(AGAIN_ENV).ok().and_then(|n| n.parse().ok());
    let Some((count, wait)) = next_start(before.unwrap_or(0), ran) else {
        return note("the recorder keeps crashing, it stays closed");
    };
    std::thread::sleep(wait);
    if computer_shuts_down() {
        return;
    }
    let started = std::env::current_exe().and_then(|exe| {
        Command::new(exe)
            .args(super::tell_crash(Crash { count, rolled, at }))
            .env_remove(AGAIN_ENV)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
    });
    if let Err(e) = started {
        note_error("the recorder did not start again", e);
    }
}

/// How many crashes in a row it is now, and how long to wait. An installer that ends all copies
/// of the program needs a moment to get to this one. `None` = leave it.
fn next_start(before: u32, ran: Duration) -> Option<(u32, Duration)> {
    let count = if ran >= RAN_WELL { 1 } else { before + 1 };
    (count <= GIVE_UP).then(|| (count, Duration::from_secs(u64::from(count))))
}

#[cfg(windows)]
fn computer_shuts_down() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
    // SAFETY: only asks for a number.
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}
#[cfg(not(windows))]
fn computer_shuts_down() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recorder_that_crashes_at_every_start_is_left_alone() {
        let short = Duration::from_secs(3);
        let mut n = 0;
        let mut starts = 0;
        while let Some((count, wait)) = next_start(n, short) {
            assert!(wait >= Duration::from_secs(1));
            n = count;
            starts += 1;
            assert!(starts < 100);
        }
        assert_eq!(starts, GIVE_UP);
        assert_eq!(next_start(n, RAN_WELL).map(|s| s.0), Some(1));
    }
}
