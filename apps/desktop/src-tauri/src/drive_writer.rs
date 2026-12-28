//! One drive's copy of the rolling take.
//!
//! Every drive has its own thread and its own queue in memory, so a drive that is slow, hung,
//! full or gone never holds up the other drive, the sound, the timecode or the screen.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use rr_bwf::{extended_windows_path, PolyBwfWriter, WriterConfig};

use crate::input_route::UNPATCHED_SRC;

/// How much sound may wait in memory for a drive before it is given up.
const MAX_WAIT_SECS: u64 = 60;
/// … and the same limit in samples (512 MB), for very many channels.
const MAX_WAIT_SAMPLES: u64 = 128 * 1024 * 1024;

enum Msg {
    Audio(Arc<Vec<f32>>),
    /// Frames nobody had room for.
    Silence(u64),
    /// Time of the first sample, and the frames that come before REC.
    Start(u64, u32),
    End,
}

/// What one drive has done so far, readable from any thread.
#[derive(Default)]
pub struct DriveStatus {
    waiting: AtomicU64,
    written: AtomicU64,
    error: Mutex<Option<String>>,
    ended: Mutex<bool>,
    end: Condvar,
}

impl DriveStatus {
    /// The first thing that went wrong is the one worth showing.
    pub fn fail(&self, why: String) {
        if let Ok(mut e) = self.error.lock() {
            e.get_or_insert(why);
        }
    }
    pub fn error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|e| e.clone())
    }
    /// Frames handed over but not on the drive yet.
    pub fn waiting(&self) -> u64 {
        self.waiting.load(Ordering::Acquire)
    }
    /// Frames on the drive.
    pub fn written(&self) -> u64 {
        self.written.load(Ordering::Acquire)
    }
    /// Wait until the file is closed. `false` = the drive is still not done after `patience`.
    pub fn wait_closed(&self, patience: Duration) -> bool {
        let Ok(g) = self.ended.lock() else {
            return false;
        };
        self.end
            .wait_timeout_while(g, patience, |ended| !*ended)
            .is_ok_and(|(g, _)| *g)
    }
    pub fn is_closed(&self) -> bool {
        self.wait_closed(Duration::ZERO)
    }
}

/// Marks the file as closed however the drive's thread ends.
struct ClosedAtEnd(Arc<DriveStatus>);

impl Drop for ClosedAtEnd {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.fail("the disk writer stopped unexpectedly".into());
        }
        if let Ok(mut g) = self.0.ended.lock() {
            *g = true;
        }
        self.0.end.notify_all();
    }
}

/// Source-channel mapping from the capture layout to the file's track layout.
#[derive(Clone)]
pub struct ChannelMap {
    in_ch: usize,
    /// One entry per output track; `None` = silence (unpatched / beyond device channels).
    sources: Vec<Option<usize>>,
    identity: bool,
    clamp: bool,
}

impl ChannelMap {
    pub fn new(in_ch: usize, sources: &[usize], float_output: bool) -> Self {
        let in_ch = in_ch.max(1);
        let mapped: Vec<Option<usize>> = if sources.is_empty() {
            vec![None]
        } else {
            sources
                .iter()
                .map(|&s| (s != UNPATCHED_SRC && s < in_ch).then_some(s))
                .collect()
        };
        let identity =
            mapped.len() == in_ch && mapped.iter().enumerate().all(|(i, &s)| s == Some(i));
        Self {
            in_ch,
            sources: mapped,
            identity,
            // 32-bit float keeps its headroom; integer PCM is clamped to full scale.
            clamp: !float_output,
        }
    }

    pub fn map<'a>(&self, chunk: &'a [f32], out: &'a mut Vec<f32>) -> &'a [f32] {
        let used = &chunk[..chunk.len() - chunk.len() % self.in_ch];
        if self.identity && !self.clamp {
            return used;
        }
        out.clear();
        out.reserve(used.len() / self.in_ch * self.sources.len());
        for frame in used.chunks_exact(self.in_ch) {
            for src in &self.sources {
                let s = src.map(|c| frame[c]).unwrap_or(0.0);
                out.push(if self.clamp { s.clamp(-1.0, 1.0) } else { s });
            }
        }
        out.as_slice()
    }
}

/// One drive's file as the recorder sees it. The writing happens on the drive's own thread.
pub struct DriveWriter {
    pub path: PathBuf,
    pub status: Arc<DriveStatus>,
    tx: Sender<Msg>,
    in_ch: usize,
}

impl DriveWriter {
    /// The time of the first sample, and how many frames of pre-roll come before REC.
    pub fn set_start(&self, time_reference: u64, pre_roll: u32) {
        let _ = self.tx.send(Msg::Start(time_reference, pre_roll));
    }
    /// Close the file once everything handed over so far is in it.
    pub fn end(&self) {
        let _ = self.tx.send(Msg::End);
    }
}

/// Why a drive did not open the take's file.
#[derive(Debug)]
pub enum NotOpened {
    /// There is a file of that name, whatever the list of names said. Another name will do.
    NameTaken(String),
    Failed(String),
}

impl From<String> for NotOpened {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

enum Ask {
    /// Open a new file of this name. A file opened before is not wanted any more.
    Open(String),
    /// The take is in the file that is open.
    Keep,
}

/// A drive that is being asked for the file names it already has, and then for a new file.
pub struct OpeningDrive {
    dir: PathBuf,
    names: Receiver<Result<HashSet<String>, String>>,
    ask: Sender<Ask>,
    opened: Receiver<Result<(), NotOpened>>,
    tx: Sender<Msg>,
    in_ch: usize,
    status: Arc<DriveStatus>,
}

const NO_ANSWER: &str = "the drive does not answer";

fn answer<T, E: From<String>>(rx: &Receiver<Result<T, E>>, until: Instant) -> Result<T, E> {
    match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
        Ok(r) => r,
        Err(RecvTimeoutError::Timeout) => Err(NO_ANSWER.to_owned().into()),
        Err(RecvTimeoutError::Disconnected) => Err("the disk writer stopped".to_owned().into()),
    }
}

impl OpeningDrive {
    /// Start the drive's thread. Nothing here waits for the drive.
    pub fn begin(dir: PathBuf, mut config: WriterConfig, map: ChannelMap) -> Result<Self, String> {
        config.never_overwrite = true;
        let (names_tx, names) = mpsc::channel();
        let (ask, asked) = mpsc::channel();
        let (opened_tx, opened) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(DriveStatus::default());
        let (st, folder, in_ch) = (Arc::clone(&status), dir.clone(), map.in_ch);
        crate::fast_thread::spawn("rr-drive", move || {
            crate::fast_thread::for_disk();
            let _closed = ClosedAtEnd(Arc::clone(&st));
            let _ = names_tx.send(names_in(&folder).map_err(|e| e.to_string()));
            if let Some(file) = open_as_asked(&folder, &config, &asked, &opened_tx) {
                write_until_end(file, &rx, &map, &st);
            }
        })?;
        Ok(Self {
            dir,
            names,
            ask,
            opened,
            tx,
            in_ch,
            status,
        })
    }

    /// The names already in the folder (upper case).
    pub fn names(&self, until: Instant) -> Result<HashSet<String>, String> {
        #[cfg(test)]
        if BLIND.get() {
            return answer(&self.names, until).map(|_| HashSet::new());
        }
        answer(&self.names, until)
    }

    /// Ask for a new file, instead of the one asked for before. Does not wait.
    pub fn open(&self, name: &str) {
        let _ = self.ask.send(Ask::Open(name.to_owned()));
    }

    /// Did that work? If this is dropped instead of kept, the new file goes away again.
    pub fn opened(&self, until: Instant) -> Result<(), NotOpened> {
        answer(&self.opened, until)
    }

    /// The take is in the open file `name`.
    pub fn keep(self, name: &str) -> DriveWriter {
        let _ = self.ask.send(Ask::Keep);
        DriveWriter {
            path: self.dir.join(name),
            status: self.status,
            tx: self.tx,
            in_ch: self.in_ch,
        }
    }
}

#[cfg(test)]
thread_local! {
    /// The list of names says nothing to callers on this thread.
    pub static BLIND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Opens files until one is kept. `None` = the take rolls without this drive.
fn open_as_asked(
    folder: &Path,
    config: &WriterConfig,
    asked: &Receiver<Ask>,
    opened: &Sender<Result<(), NotOpened>>,
) -> Option<PolyBwfWriter> {
    let mut file = None;
    while let Ok(Ask::Open(name)) = asked.recv().inspect_err(|_| discard(&mut file)) {
        discard(&mut file);
        let answer = match PolyBwfWriter::create(folder.join(name), config.clone()) {
            Ok(f) => {
                file = Some(f);
                Ok(())
            }
            Err(e) if e.is_name_taken() => Err(NotOpened::NameTaken(e.to_string())),
            Err(e) => Err(NotOpened::Failed(e.to_string())),
        };
        if opened.send(answer).is_err() {
            discard(&mut file); // too late
            return None;
        }
    }
    file
}

/// Only ever a file made here a moment ago, with no sound in it.
fn discard(file: &mut Option<PolyBwfWriter>) {
    if let Some(f) = file.take() {
        let path = extended_windows_path(f.path());
        drop(f);
        let _ = std::fs::remove_file(path);
    }
}

fn names_in(dir: &Path) -> std::io::Result<HashSet<String>> {
    let dir = extended_windows_path(dir);
    std::fs::create_dir_all(&dir)?;
    Ok(std::fs::read_dir(&dir)?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_uppercase())
        .collect())
}

fn write_until_end(
    mut file: PolyBwfWriter,
    rx: &Receiver<Msg>,
    map: &ChannelMap,
    status: &DriveStatus,
) {
    let mut mapped = Vec::new();
    let quiet = vec![0.0f32; map.in_ch * 4096];
    let result = loop {
        let wrote = match rx.recv() {
            Ok(Msg::Audio(block)) => {
                let frames = (block.len() / map.in_ch) as u64;
                let r = file.write_interleaved_f32(map.map(&block, &mut mapped));
                status.waiting.fetch_sub(frames, Ordering::AcqRel);
                r.map(|()| frames)
            }
            Ok(Msg::Silence(frames)) => {
                let mut left = frames as usize;
                let mut r = Ok(());
                while left > 0 && r.is_ok() {
                    let n = left.min(4096);
                    let zeros = &quiet[..n * map.in_ch];
                    r = file.write_interleaved_f32(map.map(zeros, &mut mapped));
                    left -= n;
                }
                r.map(|()| frames)
            }
            Ok(Msg::Start(time, pre_roll)) => file.set_start(time, pre_roll).map(|()| 0),
            Ok(Msg::End) | Err(_) => break Ok(()),
        };
        match wrote {
            Ok(n) => {
                status.written.fetch_add(n, Ordering::AcqRel);
            }
            Err(e) => break Err(e.to_string()),
        }
    };
    if let Err(e) = result {
        status.fail(e);
    }
    if let Err(e) = file.finalize() {
        status.fail(format!("could not close the file: {e}"));
    }
}

/// What became of one block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fed {
    /// Frames no drive had room for. They become silence, so the file stays in sync.
    pub lost: u64,
    /// `false` = no drive is taking sound any more.
    pub recording: bool,
}

struct Lane {
    tx: Sender<Msg>,
    status: Arc<DriveStatus>,
    owed: u64,
}

/// Hands the live sound to every drive. Never waits.
pub struct TakeFeed {
    lanes: Vec<Lane>,
    in_ch: usize,
    limit: u64,
}

impl TakeFeed {
    pub fn new<'a>(drives: impl Iterator<Item = &'a DriveWriter>, sample_rate: u32) -> Self {
        let mut in_ch = 1;
        let lanes = drives
            .map(|d| {
                in_ch = d.in_ch;
                Lane {
                    tx: d.tx.clone(),
                    status: Arc::clone(&d.status),
                    owed: 0,
                }
            })
            .collect();
        Self {
            lanes,
            in_ch,
            limit: (MAX_WAIT_SECS * u64::from(sample_rate)).min(MAX_WAIT_SAMPLES / in_ch as u64),
        }
    }

    pub fn push(&mut self, block: impl Into<Arc<Vec<f32>>>) -> Fed {
        let block = block.into();
        let frames = (block.len() / self.in_ch) as u64;
        self.lanes
            .retain(|l| l.status.error().is_none() && !l.status.is_closed());
        let limit = self.limit;
        let room = |l: &Lane| l.status.waiting() + frames <= limit;
        if self.lanes.iter().any(room) {
            // One drive has it all, so the one that is hopelessly behind is let go. It still
            // writes what is waiting for it if it ever comes back.
            self.lanes.retain(|l| {
                let keep = room(l);
                if !keep {
                    l.status.fail(NO_ANSWER.into());
                }
                keep
            });
        }
        let mut lost = 0;
        for l in &mut self.lanes {
            if room(l) {
                l.pay();
                l.status.waiting.fetch_add(frames, Ordering::AcqRel);
                let _ = l.tx.send(Msg::Audio(Arc::clone(&block)));
            } else {
                l.owed += frames;
                lost = frames;
            }
        }
        Fed {
            lost,
            recording: !self.lanes.is_empty(),
        }
    }
}

impl Lane {
    fn pay(&mut self) {
        if self.owed > 0 {
            let _ = self.tx.send(Msg::Silence(std::mem::take(&mut self.owed)));
        }
    }
}

impl Drop for TakeFeed {
    fn drop(&mut self) {
        self.lanes.iter_mut().for_each(Lane::pay);
    }
}

/// The other end of a feed without a drive (tests).
#[cfg(test)]
pub struct Memory(Receiver<Msg>, #[allow(dead_code)] ClosedAtEnd);

#[cfg(test)]
impl Memory {
    pub fn samples(&self, in_ch: usize) -> Vec<f32> {
        let mut out = Vec::new();
        for m in self.0.try_iter() {
            match m {
                Msg::Audio(b) => out.extend_from_slice(&b),
                Msg::Silence(n) => out.resize(out.len() + n as usize * in_ch, 0.0),
                _ => {}
            }
        }
        out
    }
}

#[cfg(test)]
impl DriveWriter {
    /// A drive that hangs. Its file is closed when the memory is dropped.
    pub fn hung(path: PathBuf, in_ch: usize) -> (Self, Memory) {
        let (tx, rx) = mpsc::channel();
        let status = Arc::<DriveStatus>::default();
        let end = ClosedAtEnd(Arc::clone(&status));
        let d = Self {
            path,
            status,
            tx,
            in_ch,
        };
        (d, Memory(rx, end))
    }
}

#[cfg(test)]
impl TakeFeed {
    pub fn into_memory(in_ch: usize) -> (Self, Memory) {
        let (d, memory) = DriveWriter::hung(PathBuf::new(), in_ch);
        (Self::new(std::iter::once(&d), 48_000), memory)
    }
    /// The drive may be behind as far as it likes.
    pub fn endless(mut self) -> Self {
        self.limit = u64::MAX;
        self
    }
}

#[cfg(test)]
#[path = "drive_writer_tests.rs"]
mod tests;
