//! A fault in one corner of the app must not end it, lock the keys or switch something off.
//! Whatever has to go on for as long as the app is open runs through here.

use std::cell::Cell;
use std::ops::ControlFlow;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

use tauri::ipc::Invoke;
use tauri::{Manager, Runtime};

use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::DesktopEngine;
use crate::system::error_log::{note, note_error};

pub const BANNER_FAILED_INSIDE: &str = "FAILED_INSIDE";
/// After a fault the next try waits, and longer each time, up to this.
const LONGEST_REST: Duration = Duration::from_secs(1);
/// So long without a fault: the next one counts as the first.
const WENT_WELL: Duration = Duration::from_secs(10);

type Shared = Arc<Mutex<DesktopEngine>>;

/// Something has failed and the screen does not say so yet.
static UNTOLD: AtomicBool = AtomicBool::new(false);

thread_local! {
    static HANDLED: Cell<bool> = const { Cell::new(false) };
    static CAUGHT: Cell<bool> = const { Cell::new(false) };
}

/// The next look at the meters puts the banner up. Takes no lock: it is called while a fault
/// is on its way through code that may hold the engine.
pub fn tell_soon() {
    UNTOLD.store(true, Ordering::Release);
}

fn say_so(g: &mut DesktopEngine) {
    g.push_banner(
        "CRITICAL",
        BANNER_FAILED_INSIDE,
        "SOMETHING FAILED INSIDE THE APP. The last key may not have worked. A take that rolls goes on. Check it, and start the app again after the take",
    );
    g.bump_state_rev();
}

/// The engine, also after something failed badly while it held it. Without this every key, also
/// STOP, would only get "poisoned" for an answer from then on, while the take still rolls.
pub fn lock(engine: &Mutex<DesktopEngine>) -> MutexGuard<'_, DesktopEngine> {
    engine.lock().unwrap_or_else(|poisoned| {
        engine.clear_poison();
        let mut g = poisoned.into_inner();
        say_so(&mut g);
        g
    })
}

/// Put up what is still untold, and hand the engine out again if it is locked up.
pub fn look_after(engine: &Mutex<DesktopEngine>) {
    if UNTOLD.swap(false, Ordering::AcqRel) {
        say_so(&mut lock(engine));
    } else if engine.is_poisoned() {
        drop(lock(engine));
    }
}

/// `None` = it failed badly. The fault is in the error log and the banner comes.
pub fn caught<T>(f: impl FnOnce() -> T) -> Option<T> {
    let before = CAUGHT.replace(true);
    let done = catch_unwind(AssertUnwindSafe(f)).ok();
    CAUGHT.set(before);
    done
}

/// The same for work that may well fail on what it was given (a damaged PDF), where the caller
/// says so: no banner, and nothing of what it was given gets into the error log.
pub fn handled<T>(f: impl FnOnce() -> T) -> Option<T> {
    let before = HANDLED.replace(true);
    let done = caught(f);
    HANDLED.set(before);
    done
}

pub fn is_handled() -> bool {
    HANDLED.try_with(Cell::get).unwrap_or(false)
}

/// A fault here and now does not end the program.
pub fn is_caught() -> bool {
    CAUGHT.try_with(Cell::get).unwrap_or(false)
}

/// Tries something again and again. A fault costs that one round, and a rest before the next.
#[derive(Default)]
pub struct Rounds {
    faults: u32,
    last: Option<Instant>,
}

impl Rounds {
    /// `None` = it failed. The engine can be used again and the banner is up.
    pub fn run<T>(
        &mut self,
        engine: &Mutex<DesktopEngine>,
        round: impl FnOnce() -> T,
    ) -> Option<T> {
        let done = caught(round);
        if done.is_none() {
            if self.last.is_some_and(|t| t.elapsed() > WENT_WELL) {
                self.faults = 0;
            }
            self.faults = self.faults.saturating_add(1);
            self.last = Some(Instant::now());
            say_so(&mut lock(engine));
        }
        done
    }

    /// How long to leave it alone from now on.
    pub fn rest(&self) -> Duration {
        let Some(last) = self.last else {
            return Duration::ZERO;
        };
        let all = Duration::from_millis(50) * (1 << self.faults.min(8));
        all.min(LONGEST_REST).saturating_sub(last.elapsed())
    }
}

/// Do `round` on a thread of its own, over and over, until it says that it is done.
pub fn keep_doing(
    name: &str,
    engine: Shared,
    mut round: impl FnMut(&Shared) -> ControlFlow<()> + Send + 'static,
) -> Option<JoinHandle<()>> {
    start(name, move || {
        let mut rounds = Rounds::default();
        while rounds.run(&engine, || round(&engine)) != Some(ControlFlow::Break(())) {
            std::thread::sleep(rounds.rest());
        }
    })
}

/// Do something once on a thread of its own. `std::thread::spawn` panics when the computer has
/// no thread left, and most of these are started by somebody who holds the engine.
pub fn start(name: &str, job: impl FnOnce() + Send + 'static) -> Option<JoinHandle<()>> {
    match Builder::new().name(name.to_owned()).spawn(job) {
        Ok(thread) => Some(thread),
        Err(e) => {
            note_error(&format!("no thread for {name}"), e);
            tell_soon();
            None
        }
    }
}

/// Commands that cannot take the app with them. The page's call comes in through a function of
/// the system's web view, and a fault that gets back there ends the program at once.
///
/// Those that run on the window's thread get an answer in any case. A fault in one of the others
/// ends its own task only; its key on the page then waits for ever, unless the recorder is a
/// program of its own (`two_programs::recorder`).
pub fn guarded<R: Runtime>(
    commands: impl Fn(Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    move |invoke| {
        let answer = invoke.resolver.clone();
        let page = invoke.message.webview();
        let name = invoke.message.command().to_owned();
        caught(|| commands(invoke)).unwrap_or_else(|| {
            note(&format!("the command {name} has failed"));
            if let Some(engine) = page.try_state::<SharedEngine>() {
                say_so(&mut lock(&engine.0));
            }
            // It fails once more if the answer was already on its way.
            let _ = handled(|| answer.reject(failed(&name)));
            true
        })
    }
}

/// What the page is told.
pub fn failed(command: &str) -> String {
    format!("{command} failed inside the app")
}

#[cfg(test)]
#[path = "stay_alive_tests.rs"]
mod tests;
