//! What a drive's thread does with the sound: one file for as long as the drive works.
//!
//! After an error that file is closed as well as it goes, and the take goes on in a further file
//! on the same drive (`…_PART2.WAV`). It begins with the first frame the drive never confirmed,
//! so the two may overlap, but nothing is missing between them. Until a further file can be
//! opened the sound waits in memory, as it does for a slow drive.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rr_bwf::{BwfError, PolyBwfWriter, WriterConfig};

use super::{discard, ChannelMap, DriveStatus, Msg};
use crate::takes::recorder_meta::shift_origination;
use crate::takes::take_parts::{further_name, further_uid, uid_in};

/// Further files a take may have on one drive.
const FURTHER_FILES: u32 = 4;
/// One that fails this soon counts double.
const AT_ONCE: Duration = Duration::from_secs(5);
const TRY_EVERY: Duration = Duration::from_secs(1);
/// How long a drive has after STOP to come back for the sound that still waits for it.
const TRY_AFTER_STOP: Duration = Duration::from_secs(60);
/// Sound the drive took but has not confirmed is kept as well. Usually about two seconds; only
/// after a long wait, when much is written at once, does this limit count.
const MAX_KEPT_SECS: u64 = 5;
/// Names tried for one further file.
const NAMES_TO_TRY: u32 = 20;

/// One file of a take on one drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub path: PathBuf,
    /// Its first frame, counted from the beginning of the take.
    pub first: u64,
    pub frames: u64,
    /// Closed without an error.
    pub whole: bool,
}

/// A drive error the take has survived so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub why: String,
    /// Name of the file the take goes on in. `None` = still trying to open one.
    pub goes_on_in: Option<String>,
}

/// All a further file needs to be like the first one.
pub(super) struct Home {
    pub folder: PathBuf,
    pub config: WriterConfig,
    pub map: ChannelMap,
    /// Samples from midnight to midnight.
    pub day: u64,
    #[cfg(test)]
    pub fault: Option<Fault>,
}

/// What a test may let go wrong.
#[cfg(test)]
pub enum Step<'a> {
    Open(&'a Path),
    /// Before the sound from frame `at` of the take goes into `file`, whose drive has confirmed
    /// `safe` frames.
    Write {
        file: &'a Path,
        at: u64,
        safe: u64,
    },
    Close(&'a Path),
}

#[cfg(test)]
pub type Fault = Arc<dyn Fn(Step) -> std::io::Result<()> + Send + Sync>;

#[cfg(test)]
thread_local! {
    /// For the drives opened from this thread.
    pub static FAULT: std::cell::RefCell<Option<Fault>> = const { std::cell::RefCell::new(None) };
}

#[derive(Clone)]
enum Sound {
    Block(Arc<Vec<f32>>),
    Silence(u64),
}

/// Why it does not go on in this file.
struct Failed {
    why: String,
    /// Another file may work. Not on a full drive, and not if the fault is ours.
    try_another: bool,
}

impl From<BwfError> for Failed {
    fn from(e: BwfError) -> Self {
        use std::io::ErrorKind::{QuotaExceeded, StorageFull};
        let try_another =
            matches!(&e, BwfError::Io(io) if !matches!(io.kind(), StorageFull | QuotaExceeded));
        Self {
            why: e.to_string(),
            try_another,
        }
    }
}

struct Take<'a> {
    home: &'a Home,
    status: &'a DriveStatus,
    file: Option<PolyBwfWriter>,
    /// Name of the first file, without the ending.
    stem: String,
    volume: Option<u64>,
    /// The take's frame the present file begins with.
    first: u64,
    /// Frames taken from the queue, and those that are in a file.
    taken: u64,
    done: u64,
    /// The sound the drive has not confirmed, each with the frame after its last one.
    kept: VecDeque<(u64, Sound)>,
    start: Option<(u64, u32)>,
    opened: Instant,
    left: u32,
    mapped: Vec<f32>,
    quiet: Vec<f32>,
}

pub(super) fn write_until_end(
    file: PolyBwfWriter,
    rx: &Receiver<Msg>,
    home: &Home,
    status: &DriveStatus,
) {
    let stem = file.path().file_stem().unwrap_or_default();
    status.with_parts(|p| p.push(Part::new(file.path().to_path_buf(), 0)));
    let mut take = Take {
        home,
        status,
        stem: stem.to_string_lossy().into_owned(),
        volume: volume_of(&home.folder),
        file: Some(file),
        first: 0,
        taken: 0,
        done: 0,
        kept: VecDeque::new(),
        start: None,
        opened: Instant::now(),
        left: FURTHER_FILES,
        mapped: Vec::new(),
        quiet: vec![0.0; home.map.in_ch * 4096],
    };
    loop {
        let went = match rx.recv() {
            Ok(Msg::Audio(block)) => take.sound(Sound::Block(block)),
            Ok(Msg::Silence(frames)) => take.sound(Sound::Silence(frames)),
            Ok(Msg::Start(time, pre_roll)) => take.start(time, pre_roll),
            Ok(Msg::End) | Err(_) => break,
        };
        if let Err(e) = went {
            if !take.go_on(e) {
                return;
            }
        }
    }
    take.finish();
}

impl Part {
    fn new(path: PathBuf, first: u64) -> Self {
        Self {
            path,
            first,
            frames: 0,
            whole: false,
        }
    }
}

impl Take<'_> {
    fn sound(&mut self, sound: Sound) -> Result<(), Failed> {
        self.taken += self.frames(&sound);
        self.kept.push_back((self.taken, sound.clone()));
        self.put(self.taken, &sound)
    }

    fn frames(&self, sound: &Sound) -> u64 {
        match sound {
            Sound::Block(b) => (b.len() / self.home.map.in_ch) as u64,
            Sound::Silence(n) => *n,
        }
    }

    /// Write what the present file needs of `sound`, which ends before frame `end`.
    fn put(&mut self, end: u64, sound: &Sound) -> Result<(), Failed> {
        let Some(file) = self.file.as_mut() else {
            return Ok(());
        };
        let map = &self.home.map;
        let from = self.first + file.frames_written();
        #[cfg(test)]
        if let Some(fault) = &self.home.fault {
            let step = Step::Write {
                file: file.path(),
                at: from,
                safe: file.frames_safe(),
            };
            fault(step).map_err(BwfError::from)?;
        }
        match sound {
            Sound::Block(block) => {
                let frames = (block.len() / map.in_ch) as u64;
                let begun = from.saturating_sub(end - frames).min(frames) as usize;
                let rest = &block[begun * map.in_ch..];
                file.write_interleaved_f32(map.map(rest, &mut self.mapped))?;
            }
            Sound::Silence(_) => {
                let mut left = end.saturating_sub(from) as usize;
                while left > 0 {
                    let n = left.min(4096);
                    let zeros = &self.quiet[..n * map.in_ch];
                    file.write_interleaved_f32(map.map(zeros, &mut self.mapped))?;
                    left -= n;
                }
            }
        }
        let safe = self.first + file.frames_safe();
        self.done = end;
        self.status.written.store(end, Ordering::Release);
        if let Sound::Block(_) = sound {
            let n = self.frames(sound);
            self.status.waiting.fetch_sub(n, Ordering::AcqRel);
        }
        self.forget(safe);
        let most = MAX_KEPT_SECS * u64::from(self.home.config.format.sample_rate);
        if self.done.saturating_sub(safe) > most {
            if let Some(file) = self.file.as_mut() {
                file.flush_header()?;
            }
            self.forget(self.done);
        }
        Ok(())
    }

    /// The drive has everything before `safe`.
    fn forget(&mut self, safe: u64) {
        while self.kept.front().is_some_and(|(end, _)| *end <= safe) {
            self.kept.pop_front();
        }
    }

    fn start(&mut self, time: u64, pre_roll: u32) -> Result<(), Failed> {
        self.start = Some((time, pre_roll));
        let (time, first) = (self.time(), self.first);
        match self.file.as_mut() {
            Some(f) => Ok(f.set_start(time, pre_roll.saturating_sub(clip(first)))?),
            None => Ok(()),
        }
    }

    /// Time of the first frame of the present file.
    fn time(&self) -> u64 {
        match self.start {
            Some((time, _)) if self.first > 0 => (time + self.first) % self.home.day.max(1),
            Some((time, _)) => time,
            None => 0,
        }
    }

    /// Close the present file. What its drive has not confirmed waits again if anything `failed`.
    fn close(&mut self, failed: bool) -> Result<(), Failed> {
        let Some(file) = self.file.take() else {
            return Ok(());
        };
        let (frames, safe) = (file.frames_written(), self.first + file.frames_safe());
        #[cfg(test)]
        let fault = match &self.home.fault {
            Some(fault) => fault(Step::Close(file.path())),
            None => Ok(()),
        };
        let closed = file.finalize();
        #[cfg(test)]
        let closed = fault.map_err(BwfError::from).and(closed);
        self.status.with_parts(|parts| {
            // A further file that never got any sound is only in the way.
            if frames == 0 && parts.len() > 1 {
                if let Some(empty) = parts.pop() {
                    let _ = std::fs::remove_file(rr_bwf::extended_windows_path(&empty.path));
                }
            } else if let Some(p) = parts.last_mut() {
                p.frames = frames;
                p.whole = closed.is_ok();
            }
        });
        if failed || closed.is_err() {
            self.forget(safe);
            let in_file = self.kept.iter().filter(|(end, _)| *end <= self.done);
            let again: u64 = in_file
                .filter(|(_, s)| matches!(s, Sound::Block(_)))
                .map(|(_, s)| self.frames(s))
                .sum();
            self.status.waiting.fetch_add(again, Ordering::AcqRel);
            self.status.written.store(safe, Ordering::Release);
            (self.first, self.done) = (safe, safe);
        }
        closed.map(|_| ()).map_err(|e| {
            let e = Failed::from(e);
            Failed {
                why: format!("could not close the file: {}", e.why),
                ..e
            }
        })
    }

    /// `false` = the take is over on this drive.
    fn go_on(&mut self, mut failed: Failed) -> bool {
        loop {
            if self.status.parts().len() > 1 && self.opened.elapsed() < AT_ONCE {
                self.left = self.left.saturating_sub(1);
            }
            // The feed may have given the drive up already.
            if !failed.try_another || self.left == 0 || self.status.error().is_some() {
                self.status.fail(failed.why);
                let _ = self.close(true);
                return false;
            }
            self.status.trouble_is(&failed.why, None);
            let _ = self.close(true);
            if !self.open_further(&failed.why) {
                return false;
            }
            let again: Vec<_> = self.kept.iter().cloned().collect();
            let mut puts = again.iter().map(|(end, sound)| self.put(*end, sound));
            match puts.find_map(Result::err) {
                Some(e) => failed = e,
                None => return true,
            }
        }
    }

    /// Try until there is a further file, or no hope.
    fn open_further(&mut self, why: &str) -> bool {
        loop {
            let e = match self.further_file() {
                Ok(name) => {
                    self.left -= 1;
                    self.opened = Instant::now();
                    self.status.trouble_is(why, Some(name));
                    return true;
                }
                Err(e) => e,
            };
            let too_late = self.status.stopped_for() > TRY_AFTER_STOP;
            if too_late || !e.try_another {
                self.status
                    .fail(format!("{why}. No further file could be opened: {}", e.why));
            }
            if self.status.error().is_some() {
                return false;
            }
            std::thread::sleep(TRY_EVERY);
        }
    }

    fn further_file(&mut self) -> Result<String, Failed> {
        self.is_home()?;
        let n = self.status.parts().len() + 1;
        for again in 0..NAMES_TO_TRY {
            let name = further_name(&self.stem, n, again);
            let path = self.home.folder.join(&name);
            #[cfg(test)]
            if let Some(fault) = &self.home.fault {
                fault(Step::Open(&path)).map_err(BwfError::from)?;
            }
            let file = match PolyBwfWriter::create(&path, self.config(n)) {
                Ok(f) => f,
                Err(e) if e.is_name_taken() => continue,
                Err(e) => return Err(e.into()),
            };
            // The drive may have gone in this very moment.
            if let Err(e) = self.is_home() {
                discard(&mut Some(file));
                return Err(e);
            }
            self.file = Some(file);
            self.status
                .with_parts(|p| p.push(Part::new(path, self.first)));
            return Ok(name);
        }
        Err(Failed {
            why: "there is no free name".into(),
            try_another: false,
        })
    }

    /// Like the first file, but for its own time, and the marker only if REC is in it.
    fn config(&self, n: usize) -> WriterConfig {
        let mut c = self.home.config.clone();
        c.ixml.file_uid = further_uid(&c.ixml.file_uid, n, self.first);
        c.bext.time_reference = self.time();
        shift_origination(
            &mut c.bext,
            self.first / u64::from(c.format.sample_rate.max(1)),
        );
        if let Some((_, pre_roll)) = self.start {
            let at = pre_roll.checked_sub(clip(self.first));
            let point = c.cues.as_mut().and_then(|c| c.points.first_mut());
            match (point, at) {
                (Some(point), Some(at)) => point.sample_offset = at,
                _ => c.cues = None,
            }
        }
        c
    }

    /// Is the folder still on the drive the take began on? After a drive is pulled out its folder
    /// can be an ordinary one on the system disk, or belong to the next stick.
    fn is_home(&self) -> Result<(), Failed> {
        let folder = &self.home.folder;
        let first = self.status.parts().into_iter().next();
        // The next stick may get the number of the last one, but it does not have this take. A
        // folder that is missing altogether may be made again.
        let there = first.as_ref().is_some_and(|p| p.path.is_file()) || !folder.is_dir();
        let same = there && self.volume.is_some() && volume_of(folder) == self.volume;
        // Plugged in again, a drive may get another number. The take's own first file tells.
        let has_it = || {
            let uid = uid_in(&first?.path)?;
            Some(uid == self.home.config.ixml.file_uid)
        };
        if same || has_it() == Some(true) {
            return Ok(());
        }
        Err(Failed {
            why: "the drive is gone, or another one is in its place".into(),
            try_another: true,
        })
    }

    fn finish(mut self) {
        while let Err(e) = self.close(false) {
            if self.kept.is_empty() {
                self.status.fail(e.why);
                return;
            }
            if !self.go_on(e) {
                return;
            }
        }
        self.kept.clear();
        let mut parts = self.status.parts();
        if parts.len() < 2 {
            return;
        }
        // The drive works again: files that could not be closed can be put right now.
        for p in parts.iter_mut().filter(|p| !p.whole) {
            let opts = crate::takes::take_journal::recovery_options();
            if let Ok((frames, _)) = crate::takes::take_journal::repair(&p.path, &opts, false) {
                (p.frames, p.whole) = (frames, true);
            }
        }
        self.status.with_parts(|now| *now = parts);
    }
}

/// A place in the first hours of a take, where the pre-roll is.
fn clip(frame: u64) -> u32 {
    u32::try_from(frame).unwrap_or(u32::MAX)
}

/// Which volume a folder is on, or would be on if it were made.
#[cfg(unix)]
fn volume_of(folder: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    let there = folder.ancestors().find_map(|p| std::fs::metadata(p).ok());
    there.map(|m| m.dev())
}

#[cfg(windows)]
fn volume_of(folder: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW;
    let root = crate::drives::roll_delivery::mount_of(folder)?;
    let root: Vec<u16> = root.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut serial = 0u32;
    // SAFETY: the name ends with a zero, `serial` outlives the call, the rest is not asked for.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            null_mut(),
            0,
            &mut serial,
            null_mut(),
            null_mut(),
            null_mut(),
            0,
        )
    };
    (ok != 0).then_some(u64::from(serial))
}

#[cfg(test)]
#[path = "parts_tests.rs"]
mod tests;
