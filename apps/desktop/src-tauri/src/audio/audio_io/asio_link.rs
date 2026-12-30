//! Starts a driver's own process and holds everything that ties it to the recorder: the shared
//! memory, the signal for a new block, and the certainty that it ends when the recorder does.

use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicU32;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{
    CloseHandle, DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE, INVALID_HANDLE_VALUE,
    WAIT_OBJECT_0,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
    MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, WaitForMultipleObjects,
};

use super::asio_plan::Wish;
use super::asio_ring::{Format, Words};
use super::open_gate::ASIO_PATIENCE;

/// Starts this program as the process of one driver.
pub const FLAG: &str = "--asio-host";
/// In front of what that process says: a driver may print something of its own.
pub const SAYS: &str = "RR-ASIO-HOST ";
/// A driver that needs longer to stop is ended.
const STOP_LIMIT: Duration = Duration::from_secs(2);
const NO_WINDOW: u32 = 0x0800_0000;
const HIGH_PRIORITY: u32 = 0x80;

/// What the driver's process tells the recorder.
#[derive(Debug, Serialize, Deserialize)]
pub enum Said {
    Ready(Format),
    Runs,
    /// It has let go of the interface; only its process is still there.
    Stopped,
    Refused(String),
}

/// Handles of the shared memory and the signal, valid in the driver's process.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Share {
    pub memory: usize,
    pub event: usize,
}

/// Nanoseconds of a clock that is the same in both processes.
pub fn clock() -> u64 {
    let (mut ticks, mut per_sec) = (0_i64, 0_i64);
    // SAFETY: both numbers live through the calls, which cannot fail since Windows XP.
    unsafe {
        QueryPerformanceCounter(&mut ticks);
        QueryPerformanceFrequency(&mut per_sec);
    }
    (i128::from(ticks) * 1_000_000_000 / i128::from(per_sec.max(1))) as u64
}

struct Handle(HANDLE);

// SAFETY: a handle is a number that any thread may use.
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is ours and closed only here.
        unsafe { CloseHandle(self.0) };
    }
}

fn made(h: HANDLE, what: &str) -> Result<Handle, String> {
    if h.is_null() {
        let e = std::io::Error::last_os_error();
        return Err(format!("{what}: {e}"));
    }
    Ok(Handle(h))
}

/// Memory both processes see.
pub struct Mapping {
    at: MEMORY_MAPPED_VIEW_ADDRESS,
    words: usize,
    handle: Handle,
}

// SAFETY: the memory is only used as atomic numbers.
unsafe impl Send for Mapping {}

impl Mapping {
    fn new(words: usize) -> Result<Self, String> {
        let bytes = words as u64 * 4;
        // SAFETY: new memory of our own, filled with zeros by Windows.
        let handle = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE,
                (bytes >> 32) as u32,
                bytes as u32,
                std::ptr::null(),
            )
        };
        Self::view(made(handle, "shared memory")?, words)
    }

    /// In the driver's process: the memory the recorder has made, of at least `words`.
    pub fn from_recorder(share: Share, words: usize) -> Result<Self, String> {
        Self::view(Handle(share.memory as HANDLE), words)
    }

    fn view(handle: Handle, words: usize) -> Result<Self, String> {
        // SAFETY: Windows refuses a view larger than the memory.
        let at = unsafe { MapViewOfFile(handle.0, FILE_MAP_ALL_ACCESS, 0, 0, words * 4) };
        if at.Value.is_null() {
            let e = std::io::Error::last_os_error();
            return Err(format!("shared memory: {e}"));
        }
        let view = Self { at, words, handle };
        // Every page is used once, so that it is really there when the sound comes.
        for w in view.words().iter().step_by(1024) {
            w.fetch_or(0, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(view)
    }
}

impl Words for Mapping {
    fn words(&self) -> &[AtomicU32] {
        // SAFETY: mapped for as long as `self` lives, aligned to a page, and never touched
        // other than as atomic numbers.
        unsafe { std::slice::from_raw_parts(self.at.Value.cast(), self.words) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: mapped in `view`, and nobody can hold a reference any more.
        unsafe { UnmapViewOfFile(self.at) };
    }
}

/// Why there is no running driver.
pub enum NoStart {
    /// It said so itself.
    Refused(String),
    Broke(String),
    /// It took all the time there is.
    TooSlow,
}

impl NoStart {
    pub fn why(self) -> String {
        match self {
            Self::Refused(why) | Self::Broke(why) => why,
            Self::TooSlow => "it does not answer".to_owned(),
        }
    }
}

/// What a look at the process found.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// A block has come, or the time is up.
    Look,
    Ended,
}

pub struct Link {
    child: Child,
    said: Receiver<Said>,
    event: Handle,
    /// Ends the process when this program ends, however that happens.
    _job: Option<Handle>,
}

impl Link {
    /// Load the driver in a new process and get it running.
    pub fn start(wish: &Wish) -> Result<(Self, Format, Mapping), NoStart> {
        let broke = |e: String| NoStart::Broke(e);
        let me = std::env::current_exe().map_err(|e| broke(e.to_string()))?;
        let mut child = Command::new(me)
            .arg(FLAG)
            .arg(serde_json::to_string(wish).map_err(|e| broke(e.to_string()))?)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .creation_flags(NO_WINDOW | HIGH_PRIORITY)
            .spawn()
            .map_err(|e| broke(format!("its process did not start: {e}")))?;
        let job = tie(&child);
        let (tx, said) = mpsc::channel();
        if let Some(out) = child.stdout.take() {
            std::thread::spawn(move || {
                // A driver may print anything, not only text.
                for line in BufReader::new(out).split(b'\n').map_while(Result::ok) {
                    let line = String::from_utf8_lossy(&line);
                    let json = line.split_once(SAYS).map(|(_, j)| j);
                    if let Some(s) = json.and_then(|j| serde_json::from_str(j).ok()) {
                        let _ = tx.send(s);
                    }
                }
            });
        }
        // SAFETY: a new signal of our own that resets itself.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        let mut link = Self {
            child,
            said,
            event: made(event, "signal").map_err(NoStart::Broke)?,
            _job: job,
        };
        let until = Instant::now() + ASIO_PATIENCE - Duration::from_secs(1);
        match link.open(until) {
            Ok((fmt, mem)) => Ok((link, fmt, mem)),
            Err(e) => {
                link.end();
                Err(e)
            }
        }
    }

    fn open(&mut self, until: Instant) -> Result<(Format, Mapping), NoStart> {
        let fmt = loop {
            if let Said::Ready(fmt) = self.hear(until)? {
                break fmt;
            }
        };
        if !fmt.is_sane() {
            let e = format!("it gives impossible settings: {fmt:?}");
            return Err(NoStart::Refused(e));
        }
        let mem = Mapping::new(fmt.words()).map_err(NoStart::Broke)?;
        let share = Share {
            memory: self.lend(&mem.handle)?,
            event: self.lend(&self.event)?,
        };
        let line = serde_json::to_string(&share).unwrap_or_default();
        let sent = self.child.stdin.as_mut().map(|s| writeln!(s, "{line}"));
        if !matches!(sent, Some(Ok(()))) {
            return Err(NoStart::Broke("it crashed when it was started".to_owned()));
        }
        while !matches!(self.hear(until)?, Said::Runs) {}
        Ok((fmt, mem))
    }

    fn hear(&self, until: Instant) -> Result<Said, NoStart> {
        let left = until.saturating_duration_since(Instant::now());
        match self.said.recv_timeout(left) {
            Ok(Said::Refused(why)) => Err(NoStart::Refused(why)),
            Ok(said) => Ok(said),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(NoStart::TooSlow),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(NoStart::Broke("it crashed when it was started".to_owned()))
            }
        }
    }

    /// The same handle for use in the driver's process.
    fn lend(&self, h: &Handle) -> Result<usize, NoStart> {
        let mut theirs: HANDLE = std::ptr::null_mut();
        // SAFETY: both processes are alive (we hold a handle to the child) and `theirs` is ours.
        let ok = unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                h.0,
                self.child.as_raw_handle(),
                &mut theirs,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        };
        if ok == 0 {
            return Err(NoStart::Broke("it crashed when it was started".to_owned()));
        }
        Ok(theirs as usize)
    }

    /// Wait for a block, at most for `limit`.
    pub fn wait(&self, limit: Duration) -> Event {
        let both = [self.child.as_raw_handle(), self.event.0];
        // SAFETY: both handles are ours for as long as `self` lives.
        let got = unsafe { WaitForMultipleObjects(2, both.as_ptr(), 0, limit.as_millis() as u32) };
        if got == WAIT_OBJECT_0 {
            Event::Ended
        } else {
            Event::Look
        }
    }

    /// Why it ended by itself.
    pub fn last_words(&mut self) -> String {
        if let Ok(Said::Refused(why)) = self.said.recv_timeout(Duration::from_millis(200)) {
            return why;
        }
        match self.child.try_wait() {
            Ok(Some(s)) => format!("the ASIO driver crashed ({s})"),
            _ => "the ASIO driver crashed".to_owned(),
        }
    }

    /// Let the driver stop properly, but do not wait for long.
    pub fn end(&mut self) {
        drop(self.child.stdin.take());
        let until = Instant::now() + STOP_LIMIT;
        while Instant::now() < until {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            // The end of a process can take half a second. The next one need not wait for it.
            if let Ok(Said::Stopped) = self.said.recv_timeout(Duration::from_millis(5)) {
                break;
            }
        }
        self.kill();
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Windows ends the process with the last handle of its job, so with this program.
fn tie(child: &Child) -> Option<Handle> {
    // SAFETY: a new job of our own; `limits` is plain numbers and lives through the call.
    unsafe {
        let job = made(CreateJobObjectW(std::ptr::null(), std::ptr::null()), "job").ok()?;
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        let size = std::mem::size_of_val(&limits) as u32;
        let of = std::ptr::from_ref(&limits).cast();
        let set = SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, of, size);
        let tied = set != 0 && AssignProcessToJobObject(job.0, child.as_raw_handle()) != 0;
        tied.then_some(job)
    }
}
