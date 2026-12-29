//! A small file on this computer that says what went wrong. A Windows program without a console
//! has no other place for it. Nothing is ever sent anywhere.
//!
//! No names of shows, scenes, takes or files get into it: callers hand over only what may be
//! read by anybody, and of texts that come from elsewhere everything is cut off from the first
//! word in quotes and the first path on. In STRICT NDA mode those texts are left out altogether;
//! what stays is when and where in the program it failed.
//!
//! A thread of its own writes it. Everybody else only leaves the line, so a slow disk holds up
//! nobody. Only a panic that ends the program waits a moment for it.

use std::backtrace::Backtrace;
use std::fmt::Display;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use time::OffsetDateTime;

use crate::system::stay_alive;

pub const FILE: &str = "error-log.txt";
pub const OLDER: &str = "error-log-older.txt";
/// Held while the full file is put aside: the recorder and its windows may both want to.
const LOCK: &str = "error-log.lock";
const MOST_BYTES: u64 = 1_000_000;
/// Lines that wait for the disk. More are counted and left out.
const MOST_WAITING: usize = 200;
const LONGEST_TEXT: usize = 400;
const LONGEST_TRACE: usize = 16_000;
/// How long a panic may wait for the disk.
const LAST_WORDS: Duration = Duration::from_millis(if cfg!(test) { 20_000 } else { 400 });
/// Looking up the names in a trace can take a second. It begins when nothing else has come for
/// this long, so that it never stands in front of the line that says why the program ended.
const TRACES_AFTER: Duration = Duration::from_secs(1);
/// Traces that wait for that. Of more, the oldest go.
const MOST_TRACES: usize = 16;
const WRITER: &str = "error-log";

static LOG: OnceLock<Log> = OnceLock::new();

enum Line {
    Note {
        at: OffsetDateTime,
        text: String,
        why: Option<String>,
    },
    Fault(Box<Fault>),
    /// Everything before this is in the file.
    Written(SyncSender<()>),
}

struct Fault {
    at: OffsetDateTime,
    thread: String,
    place: String,
    /// `None`: not to be told, it could be about what is in somebody's document.
    said: Option<String>,
    trace: Backtrace,
}

struct Log {
    lines: SyncSender<Line>,
    lost: &'static AtomicU32,
}

/// Write to `dir` from now on, and also what every panic in this program has to say. Call it
/// while there is only one thread (the time zone cannot be asked for later).
pub fn install(dir: &Path, who: &'static str) {
    crate::timecode::tc_clock::local_utc_offset_secs();
    let Some(log) = Log::start(dir, who, crate::system::app_settings::strict_nda) else {
        return;
    };
    if LOG.set(log).is_err() {
        return;
    }
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if on_panic(info) {
            usual(info);
        }
    }));
}

/// Something worth knowing. `text` goes into the file as it is: no names in it.
pub fn note(text: &str) {
    leave(text, None);
}

/// The same with the reason another part of the computer gave.
pub fn note_error(text: &str, why: impl Display) {
    leave(text, Some(why.to_string()));
}

fn leave(text: &str, why: Option<String>) {
    let line = Line::Note {
        at: OffsetDateTime::now_utc(),
        text: text.to_owned(),
        why,
    };
    match LOG.get() {
        Some(log) => log.leave(line),
        None => on_the_console(&line),
    }
}

/// A fault in the page. The page itself has left out everything but the kind and the place
/// (`windowErrors.ts`); in STRICT NDA mode not even that is kept.
#[tauri::command(async)]
pub fn note_window_error(message: &str) {
    note(&window_line(
        message,
        crate::system::app_settings::strict_nda(),
    ));
}

fn window_line(message: &str, strict: bool) -> String {
    if strict {
        return "a fault in the window".to_owned();
    }
    let one_line = message.replace(char::is_control, " ");
    format!("window: {}", start_of(&one_line, LONGEST_TEXT))
}

/// Before the program ends: what was left so far gets into the file.
pub fn finish(patience: Duration) {
    if let Some(log) = LOG.get() {
        log.finish(patience);
    }
}

/// The computer is about to keep nothing of the show any more: also not what may be in here.
pub fn forget(dir: &Path) {
    finish(Duration::from_secs(1));
    for name in [FILE, OLDER] {
        let _ = fs::remove_file(dir.join(name));
    }
}

/// `false`: the same as so many times before, not worth a word.
fn on_panic(info: &PanicHookInfo<'_>) -> bool {
    let place = info.location().map_or_else(
        || "?".to_owned(),
        |l| format!("{}:{}:{}", l.file(), l.line(), l.column()),
    );
    let handled = stay_alive::is_handled();
    if !handled {
        stay_alive::tell_soon();
    }
    if !is_news(&place, Instant::now()) {
        return false;
    }
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("without a name");
    let said = info.payload();
    let said = (said.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .or_else(|| said.downcast_ref::<String>().cloned());
    let fault = Fault {
        at: OffsetDateTime::now_utc(),
        thread: name.to_owned(),
        place,
        said: said.filter(|_| !handled),
        // Only the addresses. Looking up the names takes long and is left to the writer.
        trace: Backtrace::force_capture(),
    };
    let ends = ends_the_program(name, fault.said.as_deref());
    if let Some(log) = LOG.get() {
        log.leave(Line::Fault(Box::new(fault)));
        if ends {
            log.finish(LAST_WORDS);
        }
    }
    true
}

/// Only then does anybody wait for the disk: the thread that fails may hold the engine or handle
/// sound. A fault that gets to code which is not Rust comes here a second time, with these words.
fn ends_the_program(thread: &str, said: Option<&str>) -> bool {
    let at_the_border = said.is_some_and(|s| s.starts_with("panic in a "));
    at_the_border || (thread == "main" && !stay_alive::is_caught())
}

/// A place that fails again and again gets three entries and then one a minute.
fn is_news(place: &str, now: Instant) -> bool {
    static SEEN: Mutex<Vec<(String, u32, Instant)>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, times, told)) = seen.iter_mut().find(|(p, ..)| p == place) {
        let news = *times < 3 || now.saturating_duration_since(*told) > Duration::from_secs(60);
        if news {
            *times += 1;
            *told = now;
        }
        return news;
    }
    if seen.len() >= 64 {
        seen.clear();
    }
    seen.push((place.to_owned(), 1, now));
    true
}

impl Log {
    /// `strict`: is STRICT NDA mode on? Asked for each line, on the thread that writes.
    fn start(dir: &Path, who: &'static str, strict: fn() -> bool) -> Option<Self> {
        let (lines, waiting) = sync_channel(MOST_WAITING);
        let lost: &'static AtomicU32 = Box::leak(Box::default());
        let mut writer = Writer {
            dir: dir.to_path_buf(),
            who,
            strict,
            lost,
            begun: false,
            traces: Vec::new(),
        };
        std::thread::Builder::new()
            .name(WRITER.to_owned())
            .spawn(move || writer.run(&waiting))
            .ok()?;
        Some(Self { lines, lost })
    }

    fn leave(&self, line: Line) {
        if self.lines.try_send(line).is_err() {
            self.lost.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn finish(&self, patience: Duration) {
        let end = Instant::now() + patience;
        let (done, wait) = sync_channel(1);
        let mut line = Line::Written(done);
        // The queue may be full. A sender that waits by itself would have no limit.
        while let Err(e) = self.lines.try_send(line) {
            let std::sync::mpsc::TrySendError::Full(back) = e else {
                return;
            };
            if Instant::now() >= end {
                return;
            }
            line = back;
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = wait.recv_timeout(end.saturating_duration_since(Instant::now()));
    }
}

struct Writer {
    dir: PathBuf,
    who: &'static str,
    strict: fn() -> bool,
    lost: &'static AtomicU32,
    begun: bool,
    traces: Vec<(OffsetDateTime, Backtrace)>,
}

impl Writer {
    fn run(&mut self, waiting: &Receiver<Line>) {
        loop {
            let next = match self.traces.is_empty() {
                true => waiting.recv().map_err(|_| RecvTimeoutError::Disconnected),
                false => waiting.recv_timeout(TRACES_AFTER),
            };
            // A fault in here must not end the log. It cannot write about itself.
            let _ = match next {
                Ok(line) => stay_alive::handled(|| self.take(line)),
                Err(RecvTimeoutError::Timeout) => stay_alive::handled(|| self.put_a_trace()),
                Err(RecvTimeoutError::Disconnected) => return,
            };
        }
    }

    fn take(&mut self, line: Line) {
        on_the_console(&line);
        if let Line::Written(done) = line {
            while !self.traces.is_empty() {
                self.put_a_trace();
            }
            let _ = done.send(());
            return;
        }
        let quiet = (self.strict)();
        if !self.begun {
            self.begun = true;
            let from = format!(
                "Resonate Recorder {} on {} {}, code at {:#x}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH,
                install as *const () as usize
            );
            self.put(OffsetDateTime::now_utc(), &from);
        }
        let lost = self.lost.swap(0, Ordering::Relaxed);
        if lost > 0 {
            let text = format!("{lost} lines before this were left out, the disk was too slow");
            self.put(OffsetDateTime::now_utc(), &text);
        }
        match line {
            Line::Note { at, text, why } => {
                let why = why.filter(|_| !quiet).map(|w| without_names(&w));
                let why = why.map_or(String::new(), |w| format!(": {w}"));
                self.put(at, &format!("{text}{why}"));
            }
            Line::Fault(f) => {
                let said = f.said.filter(|_| !quiet).map(|s| without_names(&s));
                let said = said.map_or(String::new(), |s| format!(": {s}"));
                let head = format!("PANIC in thread {} at {}{said}", f.thread, f.place);
                self.put(f.at, &head);
                if self.traces.len() >= MOST_TRACES {
                    drop(self.traces.remove(0));
                }
                self.traces.push((f.at, f.trace));
            }
            Line::Written(_) => {}
        }
    }

    /// The newest one: if the program is ending, that is the one that says why.
    fn put_a_trace(&mut self) {
        if let Some((at, trace)) = self.traces.pop() {
            let trace = format!("{trace:#}");
            let text = format!(
                "trace of the fault at this time:\n{}",
                start_of(&trace, LONGEST_TRACE)
            );
            self.put(at, &text);
        }
    }

    /// In one piece, so that two programs never get into each other's lines. That it cannot be
    /// written is nobody's problem.
    fn put(&self, at: OffsetDateTime, text: &str) {
        let offset = crate::timecode::tc_clock::local_utc_offset_secs();
        let (day, time) = crate::timecode::tc_clock::date_time_strings_at(at, offset);
        let (who, id) = (self.who, std::process::id());
        let all = format!("{day} {time} [{who} {id}] {text}\n");
        let _ = self.append(all.as_bytes());
    }

    fn append(&self, all: &[u8]) -> std::io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let path = self.dir.join(FILE);
        if size(&path) + all.len() as u64 > MOST_BYTES {
            self.put_aside(&path);
            if size(&path) > MOST_BYTES {
                return Ok(()); // It cannot be put aside. It must not grow for ever.
            }
        }
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        file.write_all(all)
    }

    fn put_aside(&self, path: &Path) {
        let Ok(turn) = File::create(self.dir.join(LOCK)) else {
            return;
        };
        // The other program may just have done it.
        if turn.lock().is_ok() && size(path) + LONGEST_TRACE as u64 > MOST_BYTES {
            let _ = fs::rename(path, self.dir.join(OLDER));
        }
    }
}

fn size(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |m| m.len())
}

/// For whoever has started the app in a terminal. A terminal that is gone is no fault, as it
/// would be for `eprintln!`. (A panic is already there.)
fn on_the_console(line: &Line) {
    if let Line::Note { text, why, .. } = line {
        let why = why.as_ref().map_or(String::new(), |w| format!(": {w}"));
        let _ = writeln!(std::io::stderr(), "resonate-desktop: {text}{why}");
    }
}

/// A text from elsewhere up to where a name could begin: a quote or a path. (Rust quotes the
/// whole text when it is cut in the wrong place, and that can be a scene or a note.)
fn without_names(text: &str) -> String {
    const HARMLESS: [&str; 5] = [
        "`Result::unwrap()`",
        "`Option::unwrap()`",
        "`Err`",
        "`None`",
        "`Some`",
    ];
    let line = text.lines().next().unwrap_or_default();
    let mut end = line.len();
    let mut skip_to = 0;
    for (at, c) in line.char_indices() {
        if at < skip_to {
            continue;
        }
        let rest = &line[at..];
        if let Some(known) = HARMLESS.iter().find(|h| rest.starts_with(**h)) {
            skip_to = at + known.len();
            continue;
        }
        let word = line[..at].rfind(' ').map_or(0, |space| space + 1);
        let next = rest.chars().nth(1);
        let in_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let cut = match c {
            '\'' | '’' => !(in_word(line[..at].chars().next_back()) && in_word(next)),
            '"' | '`' | '“' | '”' | '‘' | '«' | '»' => true,
            '/' | '\\' => true,
            // `15_T01.WAV`
            '.' => next.is_some_and(char::is_alphabetic),
            _ => false,
        };
        if cut {
            end = if matches!(c, '/' | '\\' | '.') {
                word
            } else {
                at
            };
            break;
        }
    }
    let kept = start_of(&line[..end], LONGEST_TEXT);
    if kept.len() < text.trim_end().len() {
        format!("{}[left out]", kept)
    } else {
        kept.to_owned()
    }
}

/// At most so many bytes, without cutting a letter in two.
fn start_of(text: &str, most: usize) -> &str {
    let mut end = most.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
#[path = "error_log_tests.rs"]
mod tests;
