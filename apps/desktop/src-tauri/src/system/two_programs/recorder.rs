//! The recorder's side: it does what the page asks for, without having a window itself, and
//! sees to it that there always is one. If the windows cannot be opened as a program of their
//! own, it opens them itself: sound, files, settings and the lock stay as they are.

mod calls;
use calls::{Call, Engine};

use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::outbox::Outbox;
use super::wire::{self, Frame, Head};
use super::{AGAIN_ENV, WINDOW_FLAG};
use crate::app_core::Core;
use crate::system::error_log::{note, note_error};
use crate::system::screen::{self, Here, Screen};
use crate::system::single_instance::OnlyCopy;
use crate::system::stay_alive::{caught, lock};
use crate::system::web_guard::{self, Pace};
use crate::takes::roll_again::Rolls;
use crate::{cart::cart_setup, system::window_data, takes::persistence_bridge};

/// Where the page is, for the check that a command comes from the app's own page.
#[cfg(windows)]
const PAGE: &str = "http://tauri.localhost";
#[cfg(not(windows))]
const PAGE: &str = "tauri://localhost";
pub const BANNER_ONE_PROGRAM: &str = "ONE_PROGRAM";
/// So many windows in a row that did not open or were gone at once: it does not work this way.
const GIVE_UP: u32 = 5;
/// One that hung for all of `OPENING` counts for so many. Nobody waits that long five times.
const HUNG: u32 = 3;
/// A window that was there for so long was a good one.
const GOOD: Duration = Duration::from_secs(10);
/// A slow computer may need so long to open a window (a system service that does not answer
/// alone costs 25 s).
const OPENING: Duration = Duration::from_secs(90);
/// The program may take so long to end after it has closed the pipe.
const LEAVING: Duration = Duration::from_secs(5);

static RUNNING: AtomicBool = AtomicBool::new(false);

pub fn is_running() -> bool {
    RUNNING.load(Ordering::Acquire)
}

/// The way to the windows that are open now.
#[derive(Default)]
struct Link {
    now: Mutex<Option<Arc<Outbox>>>,
    owner: AtomicIsize,
    rolls: Mutex<Rolls>,
    /// The windows of this program, once it had to open them itself.
    here: OnceLock<Here>,
}

impl Link {
    fn push(&self, frame: impl Into<Frame>) -> bool {
        let now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(out) = now.as_ref() else {
            return false;
        };
        out.push(frame);
        true
    }

    fn set(&self, out: Option<Arc<Outbox>>) {
        self.owner.store(0, Ordering::Release);
        // New windows know nothing yet, and are told with the next look.
        *self.rolls.lock().unwrap_or_else(PoisonError::into_inner) = Rolls::No;
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = out;
    }
}

struct There(Arc<Link>);

impl Screen for There {
    fn tell(&self, event: &str, json: String) {
        if let Some(here) = self.0.here.get() {
            return here.tell(event, json);
        }
        self.0.push(Frame {
            head: Head::Event { name: event.into() },
            body: json.into_bytes(),
        });
    }

    fn front(&self) {
        if let Some(here) = self.0.here.get() {
            return here.front();
        }
        self.0.push(Head::Front);
    }

    fn close(&self) -> Result<(), String> {
        if let Some(here) = self.0.here.get() {
            return here.close();
        }
        match self.0.push(Head::Close) {
            true => Ok(()),
            false => Err("close the app now".to_owned()),
        }
    }

    fn rolls(&self, who: Rolls) {
        let mut last = self.0.rolls.lock().unwrap_or_else(PoisonError::into_inner);
        if *last != who && self.0.push(Head::Rolls { who }) {
            *last = who;
        }
    }

    fn owner(&self) -> isize {
        if let Some(here) = self.0.here.get() {
            return here.owner();
        }
        self.0.owner.load(Ordering::Acquire)
    }
}

/// How it went with one set of windows.
#[derive(Default)]
struct Shown {
    /// They were there since.
    opened: Option<Instant>,
    /// The user has closed the app.
    done: bool,
}

/// Why no more windows are opened.
#[derive(Debug, PartialEq, Eq)]
enum End {
    /// The user has closed the app.
    Closed,
    /// It does not work, and nothing is being recorded.
    NoWindow,
}

/// Windows in a row that were no good.
#[derive(Default)]
struct Failed(u32);

impl Failed {
    /// `true`: it is no use going on like this.
    fn count(&mut self, shown: &Shown, started: Instant, now: Instant) -> bool {
        let took = |since| now.saturating_duration_since(since);
        self.0 = match shown.opened {
            Some(t) if took(t) >= GOOD => 0,
            None if took(started) >= OPENING => self.0 + HUNG,
            _ => self.0 + 1,
        };
        self.0 >= GIVE_UP
    }
}

struct Recorder {
    core: Arc<Core>,
    engine: Engine,
    link: Arc<Link>,
}

/// Runs until the user closes the app. Must be called on the main thread.
pub fn run(core: Core, only_copy: OnlyCopy) {
    let engine = match Engine::new(&core) {
        Ok(e) => e,
        Err(e) => {
            note_error("not as two programs", e);
            return crate::start_as_one(core, only_copy);
        }
    };
    RUNNING.store(true, Ordering::Release);
    let link = Arc::new(Link::default());
    screen::install(There(Arc::clone(&link)));
    if let Some(crash) = super::after_crash() {
        lock(&core.engine).back_after_crash(crash);
    }
    core.begin(only_copy);
    let core = Arc::new(core);
    let recorder = Recorder { core, engine, link };
    if recorder.keep_windows_open(window_program, std::thread::sleep) == End::NoWindow {
        // Ends the program when the user closes it.
        recorder.open_them_here();
        note("as one program there is no window either");
        // Perhaps somebody rolls from the phone page meanwhile, so it does not just end.
        recorder.keep_windows_open(window_program, std::thread::sleep);
        note("no window can be opened");
    }
    recorder.core.finish();
}

impl Recorder {
    /// Until the user closes the app, or it is no use. As long as something is recorded or
    /// written it always goes on trying, at the pace of `web_guard`.
    fn keep_windows_open(
        &self,
        program: impl Fn() -> std::io::Result<Command>,
        sleep: impl Fn(Duration),
    ) -> End {
        let mut pace = Pace::default();
        let mut failed = Failed::default();
        let mut again = false;
        loop {
            let started = Instant::now();
            let shown = caught(|| program().and_then(|p| self.show(p, again)));
            let shown = shown.unwrap_or_else(|| Err(std::io::Error::other("a fault inside")));
            let shown = shown.unwrap_or_else(|e| {
                note_error("the window did not start", e);
                Shown::default()
            });
            self.link.set(None);
            if shown.done {
                return End::Closed;
            }
            again |= shown.opened.is_some();
            if failed.count(&shown, started, Instant::now()) && !self.is_busy() {
                return End::NoWindow;
            }
            sleep(pace.wait(Instant::now()));
        }
    }

    /// A take rolls or is about to, or a drive still writes one.
    fn is_busy(&self) -> bool {
        let g = lock(&self.core.engine);
        g.who_rolls() != Rolls::No || g.recorder.must_stay_open()
    }

    /// The windows as part of this program, for this run. The interface stays open, and the
    /// setting is not touched: the next start tries it apart again. Comes back only if this does
    /// not work either.
    fn open_them_here(&self) {
        note("no window opens as a program of its own, so it is one program");
        // What listened for the windows before.
        let nobody = Arc::new(Outbox::default());
        nobody.close();
        self.engine.call(&nobody, Call::plain("stop_live_follow"));
        // Everything is on the disk, should this go wrong badly.
        let engine = Arc::clone(&self.core.engine);
        persistence_bridge::save_later(move || cart_setup::save_now(&engine));
        persistence_bridge::finish_saving(Duration::from_secs(10));
        window_data::place_window_data(&rr_storage::resolve_current_exe_paths(None, false));
        RUNNING.store(false, Ordering::Release);
        self.say_one_program();
        let link = Arc::clone(&self.link);
        let core = Arc::clone(&self.core);
        let done = caught(|| {
            crate::run_as_one(core, move |app| {
                let _ = link.here.set(Here(app.clone()));
            });
        });
        if done.is_none() {
            note("opening the window failed badly");
        }
        RUNNING.store(true, Ordering::Release);
        // It is not one program after all.
        let mut g = lock(&self.core.engine);
        g.clear_banner(BANNER_ONE_PROGRAM);
        g.bump_state_rev();
    }

    fn say_one_program(&self) {
        let mut g = lock(&self.core.engine);
        g.push_banner(
            "WARNING",
            BANNER_ONE_PROGRAM,
            "THE APP RUNS AS ONE PROGRAM until you close it, because its window did not open as a program of its own. Recording works as usual. The next start tries it again. The switch is in SETTINGS, SYSTEM & MODELS: RECORDER AND WINDOW APART",
        );
        g.bump_state_rev();
    }

    /// Open the windows and serve them until they are gone. `again`: they were there before.
    fn show(&self, program: Command, again: bool) -> std::io::Result<Shown> {
        let mut child = start_window(program)?;
        let (Some(to), Some(mut from)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        };
        let out = Arc::new(Outbox::default());
        let mut shown = Shown::default();
        let life = Life::default();
        std::thread::scope(|s| {
            s.spawn(|| out.pour(to));
            s.spawn(|| life.guard(&mut child, &out));
            loop {
                match wire::read(&mut from) {
                    Ok(Some(frame)) => {
                        self.take(frame, &out, again, &mut shown);
                        life.opened.store(shown.opened.is_some(), Ordering::Release);
                    }
                    Ok(None) => break,
                    Err(e) => {
                        note_error("message from the window", e);
                        break;
                    }
                }
            }
            out.close();
            life.gone.store(true, Ordering::Release);
        });
        Ok(shown)
    }

    fn take(&self, frame: Frame, out: &Arc<Outbox>, again: bool, shown: &mut Shown) {
        let body = frame.body;
        match frame.head {
            Head::Hello { owner } => {
                // Nothing is sent before: a window that is still opening does not read.
                self.link.set(Some(Arc::clone(out)));
                self.link.owner.store(owner, Ordering::Release);
                shown.opened = Some(Instant::now());
                if again {
                    web_guard::say_so(&self.core.engine);
                }
            }
            Head::Call {
                id,
                cmd,
                headers,
                raw,
            } => {
                let call = Call {
                    id,
                    cmd,
                    headers,
                    raw,
                    body,
                };
                self.engine.call(out, call);
            }
            Head::MayIClose if !shown.done && self.core.may_close() => {
                shown.done = true;
                out.push(Head::End);
                out.close();
            }
            Head::PageBack => web_guard::say_so(&self.core.engine),
            _ => {}
        }
    }
}

/// What is known about the window's program.
#[derive(Default)]
struct Life {
    /// It has reported in.
    opened: AtomicBool,
    /// It has closed the pipe.
    gone: AtomicBool,
}

impl Life {
    /// Returns when the window's program has ended; one that hangs is ended.
    fn guard(&self, child: &mut Child, out: &Outbox) {
        let started = Instant::now();
        let mut left = None;
        while let Ok(None) = child.try_wait() {
            let now = Instant::now();
            if self.hangs(started, &mut left, now) || out.is_stuck(now) {
                note("the window hangs, it is ended");
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn hangs(&self, started: Instant, left: &mut Option<Instant>, now: Instant) -> bool {
        if self.gone.load(Ordering::Acquire) {
            let left = *left.get_or_insert(now);
            return now.saturating_duration_since(left) > LEAVING;
        }
        !self.opened.load(Ordering::Acquire) && now.saturating_duration_since(started) > OPENING
    }
}

/// This program once more, as the windows.
fn window_program() -> std::io::Result<Command> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg(WINDOW_FLAG).env(
        AGAIN_ENV,
        super::after_crash().map_or(0, |c| c.count).to_string(),
    );
    Ok(cmd)
}

fn start_window(mut program: Command) -> std::io::Result<Child> {
    program.stdin(Stdio::piped()).stdout(Stdio::piped());
    let child = program.spawn()?;
    // The user has started the recorder, so the recorder has the right to the front.
    #[cfg(windows)]
    // SAFETY: only a process id.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id());
    }
    Ok(child)
}

#[cfg(test)]
#[path = "recorder_tests.rs"]
mod tests;
