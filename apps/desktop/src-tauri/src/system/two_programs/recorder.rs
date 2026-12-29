//! The recorder's side: it does what the page asks for, without having a window itself, and
//! sees to it that there always is one. If the windows cannot be opened as a program of their
//! own, it opens them itself: sound, files, settings and the lock stay as they are.

use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use tauri::http::{HeaderMap, HeaderName, HeaderValue};
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponse, InvokeResponseBody};
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::{App, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use super::outbox::Outbox;
use super::wire::{self, Frame, Head};
use super::{AGAIN_ENV, WINDOW_FLAG};
use crate::app_core::{self, Core};
use crate::system::error_log::{note, note_error};
use crate::system::screen::{self, Here, Screen};
use crate::system::single_instance::OnlyCopy;
use crate::system::stay_alive::{self, caught, lock};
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

/// Runs the commands. Tauri needs a page to send them from; this one is never drawn.
struct Engine {
    page: WebviewWindow<MockRuntime>,
    url: Url,
    _app: App<MockRuntime>,
}

impl Engine {
    fn new(core: &Core) -> Result<Self, String> {
        let app = core
            .manage(mock_builder())
            .invoke_handler(app_core::commands())
            .build(mock_context(noop_assets()))
            .map_err(|e| e.to_string())?;
        let page = WebviewWindowBuilder::new(&app, screen::MAIN, WebviewUrl::default())
            .build()
            .map_err(|e| e.to_string())?;
        let url = Url::parse(PAGE).map_err(|e| e.to_string())?;
        Ok(Self {
            page,
            url,
            _app: app,
        })
    }

    /// The answer goes to the windows that asked, also when it takes long and others came.
    fn call(&self, out: &Arc<Outbox>, call: Call) {
        let id = call.id;
        let refuse = |why: String| out.push(answer(id, InvokeResponse::Err(why.into())));
        let body = if call.raw {
            InvokeBody::Raw(call.body)
        } else {
            match serde_json::from_slice(&call.body) {
                Ok(v) => InvokeBody::Json(v),
                Err(e) => return refuse(format!("{}: {e}", call.cmd)),
            }
        };
        let request = InvokeRequest {
            cmd: call.cmd.clone(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: self.url.clone(),
            body,
            headers: header_map(call.headers),
            invoke_key: INVOKE_KEY.to_owned(),
        };
        let page: tauri::Webview<MockRuntime> = self.page.as_ref().clone();
        let owed = Owed {
            to: Some(Arc::clone(out)),
            id,
            cmd: call.cmd,
        };
        // A command that fails badly must not take the recording with it.
        let _ = caught(|| {
            page.on_message(
                request,
                Box::new(move |_, _, response, _, _| owed.answer(response)),
            );
        });
    }
}

/// The answer to a command. If it fails badly nobody gives one, not even an error, and the key
/// on the page would wait for ever. So this does when it is thrown away.
struct Owed {
    to: Option<Arc<Outbox>>,
    id: u64,
    cmd: String,
}

impl Owed {
    fn answer(mut self, response: InvokeResponse) {
        if let Some(to) = self.to.take() {
            to.push(answer(self.id, response));
        }
    }
}

impl Drop for Owed {
    fn drop(&mut self) {
        if let Some(to) = self.to.take() {
            let why = stay_alive::failed(&self.cmd);
            to.push(answer(self.id, InvokeResponse::Err(why.into())));
        }
    }
}

struct Call {
    id: u64,
    cmd: String,
    headers: Vec<(String, String)>,
    raw: bool,
    body: Vec<u8>,
}

impl Call {
    /// Without anything to go with it, and nobody waits for the answer.
    fn plain(cmd: &str) -> Self {
        Self {
            id: 0,
            cmd: cmd.into(),
            headers: Vec::new(),
            raw: false,
            body: b"{}".to_vec(),
        }
    }
}

fn header_map(all: Vec<(String, String)>) -> HeaderMap {
    all.into_iter()
        .filter_map(|(k, v)| {
            let name = HeaderName::try_from(k).ok()?;
            Some((name, HeaderValue::try_from(v).ok()?))
        })
        .collect()
}

fn answer(id: u64, response: InvokeResponse) -> Frame {
    let (ok, raw, body) = match response {
        InvokeResponse::Ok(InvokeResponseBody::Json(s)) => (true, false, s.into_bytes()),
        InvokeResponse::Ok(InvokeResponseBody::Raw(b)) => (true, true, b),
        InvokeResponse::Err(e) => (false, false, e.0.to_string().into_bytes()),
    };
    Frame {
        head: Head::Answer { id, ok, raw },
        body,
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
mod tests {
    use super::*;

    #[test]
    fn a_window_gets_time_to_open_but_not_forever() {
        let (life, mut left, t) = (Life::default(), None, Instant::now());
        let mut hangs = |life: &Life, secs| life.hangs(t, &mut left, t + Duration::from_secs(secs));
        assert!(!hangs(&life, 60), "still opening");
        assert!(hangs(&life, 100));
        life.opened.store(true, Ordering::Release);
        assert!(!hangs(&life, 9999));
        life.gone.store(true, Ordering::Release);
        assert!(!hangs(&life, 10_000), "it may take a moment to leave");
        assert!(hangs(&life, 10_010));
    }

    fn recorder(name: &str) -> Recorder {
        let core = Core::new(&std::env::temp_dir().join(name));
        Recorder {
            engine: Engine::new(&core).unwrap_or_else(|e| panic!("{e}")),
            core: Arc::new(core),
            link: Arc::new(Link::default()),
        }
    }

    /// It starts, says something that is no message, and is gone: this test program itself.
    fn no_window() -> std::io::Result<Command> {
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.arg("--help");
        Ok(cmd)
    }

    #[test]
    fn without_a_window_it_becomes_one_program_soon() {
        let r = recorder("rr-no-window");
        for program in [no_window, || Err(std::io::ErrorKind::NotFound.into())] {
            let waited = Mutex::new(Vec::new());
            let end = r.keep_windows_open(program, |d| waited.lock().unwrap().push(d));
            assert_eq!(end, End::NoWindow);
            let waited = waited.into_inner().unwrap();
            assert_eq!(waited.len() as u32, GIVE_UP - 1);
            assert!(waited.iter().sum::<Duration>() < Duration::from_secs(12));
        }
        r.say_one_program();
        let g = r.core.engine.lock().unwrap();
        let b = g.state.banners.iter();
        let b = b.filter(|b| b.code == BANNER_ONE_PROGRAM);
        assert_eq!(b.count(), 1);
    }

    #[test]
    fn a_take_that_rolls_is_never_given_up() {
        let r = recorder("rr-no-window-take");
        let engine = &r.core.engine;
        {
            let mut g = engine.lock().unwrap();
            g.allow_offline_record = true;
            let dir = std::env::temp_dir().join(format!("rr-no-window-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            g.set_storage_paths(dir.display().to_string(), None)
                .unwrap();
            g.start_record().unwrap();
        }
        let tried = Mutex::new(Vec::new());
        let end = r.keep_windows_open(no_window, |d| {
            let mut tried = tried.lock().unwrap();
            tried.push(d);
            let mut g = engine.lock().unwrap();
            if tried.len() < 30 {
                assert!(g.is_recording());
            } else if g.is_recording() {
                g.stop_record().unwrap();
            }
        });
        assert_eq!(end, End::NoWindow);
        let tried = tried.into_inner().unwrap();
        assert_eq!(
            tried.len(),
            30,
            "it goes on trying until the take has ended"
        );
        assert_eq!(tried[29], Duration::from_secs(15), "but does not spin");
        assert_eq!(engine.lock().unwrap().state.takes.len(), 1);
    }

    #[test]
    fn a_good_window_makes_up_for_bad_ones() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let mut f = Failed::default();
        let (none, soon) = (Shown::default(), |s| Shown {
            opened: Some(at(s)),
            done: false,
        });
        for _ in 0..4 {
            assert!(!f.count(&none, t, at(1)));
        }
        assert!(!f.count(&soon(2), t, at(20)), "it was there for 18 s");
        for _ in 0..4 {
            assert!(!f.count(&soon(2), t, at(3)), "gone at once");
        }
        assert!(f.count(&soon(2), t, at(3)));
        let mut hangs = Failed::default();
        assert!(!hangs.count(&none, t, at(90)));
        assert!(hangs.count(&none, t, at(90)), "not five times 90 s");
    }

    #[test]
    fn a_command_that_ends_without_an_answer_is_refused() {
        let out = Arc::new(Outbox::default());
        let owed = Owed {
            to: Some(Arc::clone(&out)),
            id: 9,
            cmd: "set_bridges".into(),
        };
        // This is what is left of a command that runs beside the window's thread and fails.
        let task = tauri::async_runtime::spawn(async move {
            let _owed = owed;
            std::panic::resume_unwind(Box::new("a fault"));
        });
        assert!(tauri::async_runtime::block_on(task).is_err());
        out.close();
        let mut pipe = Vec::new();
        out.pour(&mut pipe);
        let Ok(Some(f)) = wire::read(&mut &pipe[..]) else {
            panic!("the key on the page waits for ever")
        };
        assert!(matches!(
            f.head,
            Head::Answer {
                id: 9,
                ok: false,
                ..
            }
        ));
    }

    #[test]
    fn a_command_is_done_without_a_window() {
        let core = Core::new(&std::env::temp_dir().join("rr-two-programs"));
        let engine = Engine::new(&core).unwrap_or_else(|e| panic!("{e}"));
        let out = Arc::new(Outbox::default());
        let ask = |cmd: &str, body: &str| {
            let call = Call {
                id: 5,
                cmd: cmd.into(),
                headers: vec![("x-a".into(), "b".into())],
                raw: false,
                body: body.into(),
            };
            engine.call(&out, call);
        };
        ask("set_pre_roll_secs", r#"{"secs":7}"#);
        ask("set_pre_roll_secs", r#"{"secs":"many"}"#);
        ask("no_such_command", "{}");
        ask("set_pre_roll_secs", "{");
        out.close();
        let mut pipe = Vec::new();
        out.pour(&mut pipe);
        let mut from = &pipe[..];
        let mut got = Vec::new();
        while let Ok(Some(f)) = wire::read(&mut from) {
            let Head::Answer { id: 5, ok, .. } = f.head else {
                panic!("{:?}", f.head)
            };
            got.push((ok, String::from_utf8_lossy(&f.body).into_owned()));
        }
        assert_eq!(got.len(), 4, "every call gets an answer: {got:?}");
        assert_eq!(got[0], (true, "7".to_owned()));
        assert!(got[1..].iter().all(|(ok, _)| !ok), "{got:?}");
        assert!(core.engine.lock().is_ok_and(|g| g.state.pre_roll_secs == 7));
    }
}
