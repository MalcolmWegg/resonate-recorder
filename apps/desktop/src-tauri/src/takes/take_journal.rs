//! What survives when the app or the computer stops in the middle of a take.
//!
//! While a take is rolling, a small file (`take-in-progress.json`) in the recording folder
//! describes it. Stopping the take normally removes the file. If it is still there when the
//! folder is next opened, the take was cut off: its WAV header is repaired up to the last
//! audio on disk (primary and backup) and the take is added to the log, clearly marked.
//!
//! The file is locked while recording, so a second copy of the app never "repairs" a take
//! that is still rolling. The lock disappears with the process, however it ended.
//!
//! The file of a stopped take stays until that take is in the log, which can last on a slow
//! drive. A take started meanwhile is described in a second file (`take-in-progress-2.json`).

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use rr_bwf::{needs_recovery, read_metadata, recover_file, RecoveryOptions};

use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::TakeDto;
use crate::takes::drive_writer::Part;
use crate::takes::persistence_bridge::{load_session_from_disk, persist_takes, save_later};
use crate::takes::recorder_bridge::same_folder;
use crate::takes::take_parts::{after_a_crash, entries, length, CutOff};
use crate::timecode::tc_clock::{
    format_duration_hms, local_date_time_strings, local_utc_offset_secs, tc_str_to_samples,
};

pub const JOURNAL_FILE: &str = "take-in-progress.json";
pub const BANNER_TAKE_RECOVERED: &str = "TAKE_RECOVERED";
/// Begins the note of a take that was cut off.
pub const CUT_OFF: &str = "TAKE CUT OFF";
pub const BANNER_FOLDER: &str = "REC_FOLDER";
pub const BANNER_TAKE_LIST: &str = "TAKE_LIST";

/// Takes that can wait for the log at once. The next one is told it has no description.
const JOURNAL_FILES: usize = 20;

/// How long a repair is tried again at each start when no drive is missing.
const TRY_AGAIN: Duration = Duration::from_secs(7 * 24 * 3600);

fn journal_paths(dir: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    (1..=JOURNAL_FILES).map(|n| match n {
        1 => dir.join(JOURNAL_FILE),
        n => dir.join(format!("take-in-progress-{n}.json")),
    })
}

/// Descriptions this copy of the app holds, or is about to remove.
static OWN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn own() -> std::sync::MutexGuard<'static, Vec<PathBuf>> {
    OWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps the name taken until the file is really gone.
struct Name(PathBuf);

impl Name {
    /// `None` = this copy of the app is using it.
    fn take(path: PathBuf) -> Option<Self> {
        let mut own = own();
        if own.contains(&path) {
            return None;
        }
        own.push(path.clone());
        Some(Self(path))
    }
}

impl Drop for Name {
    fn drop(&mut self) {
        own().retain(|p| *p != self.0);
    }
}

/// What is written there: the take, and the ID inside its files, which also finds the further
/// ones a drive error led to.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Description {
    #[serde(flatten)]
    take: TakeDto,
    #[serde(default)]
    recording_uid: String,
}

/// The open, locked description of the take being recorded.
pub struct TakeJournal {
    file: File,
    name: Name,
}

impl TakeJournal {
    /// Describe a take that has just started rolling. Safely on disk when this returns.
    pub fn begin(dir: &Path, take: &TakeDto, uid: &str) -> Result<Self, String> {
        let (mut file, name) = Self::unused(dir)?;
        let what = Description {
            take: take.clone(),
            recording_uid: uid.to_owned(),
        };
        let json = serde_json::to_vec_pretty(&what).map_err(|e| e.to_string())?;
        file.set_len(0)
            .and_then(|()| file.write_all(&json))
            .and_then(|()| file.sync_all())
            .map_err(|e| e.to_string())?;
        Ok(Self { file, name })
    }

    /// A new description. One that is there already belongs to a take that could not be
    /// repaired yet: its drive may be back at the next start.
    fn unused(dir: &Path) -> Result<(File, Name), String> {
        for name in journal_paths(dir).filter_map(Name::take) {
            let waiting = name.0.exists();
            let file = OpenOptions::new()
                .create_new(!waiting)
                .read(true)
                .write(true)
                .open(&name.0);
            let file = match file {
                Ok(f) => f,
                Err(_) if waiting => continue,
                Err(e) => return Err(e.to_string()),
            };
            if let Err(TryLockError::WouldBlock) = file.try_lock() {
                return Err("another copy of the app is recording to this folder".into());
            }
            if !waiting {
                return Ok((file, name));
            }
        }
        Err("too many takes are still waiting for the drive".into())
    }

    /// The take is finished. The description goes once the take is in the log.
    pub fn finish(self) {
        save_later(move || {
            drop(self.file);
            let _ = fs::remove_file(&self.name.0);
        });
    }

    /// The descriptions left behind by takes that never finished, oldest take first. Nothing
    /// that this or another copy of the app is recording right now.
    fn left_behind(dir: &Path) -> Vec<(Self, Result<Description, String>)> {
        let mut paths: Vec<PathBuf> = journal_paths(dir).filter(|p| p.is_file()).collect();
        paths.sort_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok());
        paths.into_iter().filter_map(Self::read_back).collect()
    }

    fn read_back(path: PathBuf) -> Option<(Self, Result<Description, String>)> {
        let name = Name::take(path)?;
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&name.0)
            .ok()?;
        if let Err(TryLockError::WouldBlock) = file.try_lock() {
            return None;
        }
        let mut text = String::new();
        let take = file
            .seek(SeekFrom::Start(0))
            .and_then(|_| file.read_to_string(&mut text))
            .map_err(|e| e.to_string())
            .and_then(|_| serde_json::from_str(&text).map_err(|e| e.to_string()));
        Some((Self { file, name }, take))
    }
}

/// Both recording folders are there and the repair failed for days: another try gives the same.
fn is_hopeless(take: &TakeDto, journal: &TakeJournal) -> bool {
    let mut files = [&take.file_path, &take.backup_path].into_iter().flatten();
    // Folder, roll, file.
    let folder = |f| Path::new(f).ancestors().nth(2);
    let there = files.all(|f| folder(f).is_some_and(Path::is_dir));
    let written = journal.file.metadata().and_then(|m| m.modified()).ok();
    let age = written.and_then(|t| t.elapsed().ok());
    there && age.is_some_and(|a| a > TRY_AGAIN)
}

/// Make one interrupted WAV whole again and return `(frames, sample rate)` on disk.
pub(crate) fn repair(
    path: &Path,
    opts: &RecoveryOptions,
    broken: bool,
) -> Result<(u64, u32), String> {
    if !path.is_file() {
        return Err(format!("{} is missing", path.display()));
    }
    if broken || needs_recovery(path).map_err(|e| e.to_string())? {
        recover_file(path, opts).map_err(|e| e.to_string())?;
    }
    let meta = read_metadata(path).map_err(|e| e.to_string())?;
    if meta.frame_count == 0 {
        return Err("no audio had reached the drive yet".into());
    }
    Ok((meta.frame_count, meta.format.sample_rate.max(1)))
}

pub(crate) fn recovery_options() -> RecoveryOptions {
    let (date, time) = local_date_time_strings(local_utc_offset_secs());
    RecoveryOptions {
        recorder_id: "Resonate Recorder".into(),
        date,
        time,
        ..RecoveryOptions::default()
    }
}

/// Repair the files of `take` and fill in what is only known afterwards.
fn repair_take(take: &mut TakeDto) -> Result<(), String> {
    let opts = recovery_options();
    let primary = take.file_path.clone().unwrap_or_default();
    let backup = take.backup_path.clone();
    // One copy may look whole by chance. The repair leaves a line in the file, so both get it
    // or they would no longer be the same.
    let broken = [Some(&primary), backup.as_ref()]
        .into_iter()
        .flatten()
        .any(|p| needs_recovery(p).unwrap_or(false));
    let copy = backup.as_ref().map(|b| repair(Path::new(b), &opts, broken));
    let main = match primary.as_str() {
        "" => Err("a later take has its name".to_owned()),
        p => repair(Path::new(p), &opts, broken),
    };
    let (frames, sample_rate) = match main {
        Ok(v) => v,
        // The main drive lost it, but the backup drive has it.
        Err(e) => match (&copy, &backup) {
            (Some(Ok(v)), Some(b)) => {
                take.notes = join_notes(
                    &take.notes,
                    &format!("main copy lost ({e}), using the backup"),
                );
                take.file_path = Some(b.clone());
                take.backup_path = None;
                take.mirror_verified = Some(false);
                *v
            }
            _ => return Err(e),
        },
    };
    if take.backup_path.is_some()
        && copy.as_ref().and_then(|c| c.as_ref().ok()).map(|c| c.0) != Some(frames)
    {
        let what = match copy {
            Some(Ok((n, sr))) => format!("{:.1} s long", n as f64 / f64::from(sr)),
            Some(Err(e)) => format!("not usable: {e}"),
            None => "missing".into(),
        };
        take.notes = join_notes(&take.notes, &format!("backup copy is {what}"));
        take.backup_path = None;
        take.mirror_verified = Some(false);
    }
    take.sample_rate = Some(sample_rate);
    take.duration_secs = frames as f64 / f64::from(sample_rate);
    take.duration_tc = format_duration_hms(take.duration_secs);
    take.verified = true;
    Ok(())
}

pub fn join_notes(notes: &str, add: &str) -> String {
    match notes.trim() {
        "" => add.to_owned(),
        n => format!("{n}; {add}"),
    }
}

impl DesktopEngine {
    /// If a take in the current recording folder was cut off, repair it, log it and tell the
    /// operator. Returns the IDs, newest last, so the caller can have them hashed and checked.
    pub(crate) fn recover_interrupted_takes(&mut self) -> Vec<String> {
        let dir = PathBuf::from(self.recorder_primary_dir());
        TakeJournal::left_behind(&dir)
            .into_iter()
            .flat_map(|(journal, take)| self.recover_take(&dir, journal, take))
            .collect()
    }

    fn recover_take(
        &mut self,
        dir: &Path,
        journal: TakeJournal,
        take: Result<Description, String>,
    ) -> Vec<String> {
        let (mut take, uid) = match take {
            Ok(d) => (d.take, d.recording_uid),
            Err(_) => {
                self.push_banner(
                    "CRITICAL",
                    BANNER_TAKE_RECOVERED,
                    &format!("A take was cut off when the app or computer stopped, and its details could not be read. Check the newest file in {}", dir.display()),
                );
                journal.finish();
                return Vec::new();
            }
        };
        let mut same_file = self
            .state
            .takes
            .iter()
            .filter(|t| t.file_path == take.file_path)
            .peekable();
        if same_file.peek().is_some() {
            if same_file.any(|t| t.tc_start == take.tc_start) {
                // Stopped and logged; only the clean-up was missed.
                journal.finish();
                return Vec::new();
            }
            // The main file was lost, and a later take got its name. That one is not touched.
            take.file_path = None;
        }
        let name = format!("Scene {} take {}", take.scene, take.take);
        let parts = match after_a_crash(&mut take, &uid) {
            CutOff::Parts(parts) => parts,
            CutOff::OneFile => Vec::new(),
        };
        let repaired = match parts.is_empty() {
            true => repair_take(&mut take),
            false => Ok(()),
        };
        if let Err(e) = repaired {
            self.push_banner(
                "CRITICAL",
                BANNER_TAKE_RECOVERED,
                &format!("{name} was cut off when the app or computer stopped and could not be repaired: {e} ({})", take.filename),
            );
            // The description stays, so the next start tries again.
            if is_hopeless(&take, &journal) {
                journal.finish();
            }
            return Vec::new();
        }
        let rate = take.sample_rate.unwrap_or(48_000).max(1);
        let secs = match parts.is_empty() {
            true => take.duration_secs,
            false => length(&parts) as f64 / f64::from(rate),
        };
        take.notes = join_notes(
            &take.notes,
            &format!("{CUT_OFF} when the app or computer stopped, {secs:.1} s saved"),
        );
        let mut takes = match parts.is_empty() {
            true => vec![take.clone()],
            false => {
                let time = |p: &Part| Some(read_metadata(&p.path).ok()?.bext?.time_reference);
                let first = parts.first().filter(|p| p.first == 0).and_then(time);
                let start =
                    first.or_else(|| tc_str_to_samples(&take.tc_start, &self.state.fps, rate).ok());
                entries(&take, &parts, start.unwrap_or(0), &self.state.fps)
            }
        };
        for t in &mut takes {
            t.id = self.next_take_id();
        }
        self.push_banner(
            "WARNING",
            BANNER_TAKE_RECOVERED,
            &format!("{name} was cut off when the app or computer stopped. {secs:.1} s saved, repaired and in the take list"),
        );
        // Carry on from the slate of the take that was cut off.
        self.state.roll = take.roll.clone();
        self.state.scene = take.scene.clone();
        if !take.wild_track {
            self.state.take = take.take.saturating_add(1);
        }
        for t in &takes {
            self.state.takes.insert(0, t.clone());
        }
        persist_takes(&takes, &self.state, dir);
        journal.finish();
        takes.into_iter().map(|t| t.id).collect()
    }

    /// The next unused take ID. Counting the takes is not enough: after one is removed, or
    /// after switching to a folder that already has some, a count would reuse a logged ID and
    /// overwrite that take in the log.
    pub(crate) fn next_take_id(&mut self) -> String {
        let last = self
            .state
            .takes
            .iter()
            .filter_map(|t| t.id.strip_prefix("tk-")?.parse::<u64>().ok())
            .max()
            .unwrap_or(0);
        self.last_take_seq = self.last_take_seq.max(last) + 1;
        format!("tk-{:04}", self.last_take_seq)
    }

    /// Scene, take, roll and take list of the show in `folder`.
    pub(crate) fn read_show(&mut self, folder: &Path) {
        self.clear_banner(BANNER_TAKE_LIST);
        if let Err(e) = load_session_from_disk(&mut self.state, folder) {
            self.push_banner("CRITICAL", BANNER_TAKE_LIST, &e);
            // The IDs in there are not known. A new take must not get one of them: it would be
            // written over that take as soon as the list can be read again.
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let far = now.map_or(1_000_000, |d| d.as_secs());
            self.last_take_seq = self.last_take_seq.max(far);
        }
    }

    /// Start in the recording folders of the last session. A drive that is not connected is
    /// reported and never created: that would quietly record to the system drive.
    pub(crate) fn reopen_folders(&mut self, primary: Option<&str>, backup: Option<&str>) {
        let Some(primary) = primary else { return };
        if !Path::new(primary).is_dir() {
            let now = self.recorder_primary_dir();
            self.push_banner(
                "CRITICAL",
                BANNER_FOLDER,
                &format!("Recording folder {primary} is not connected. Recording to {now} with NO BACKUP until you reconnect it and restart, or pick a folder in Settings, Storage"),
            );
            return;
        }
        let twice = backup.is_some_and(|b| same_folder(Path::new(primary), Path::new(b)));
        let there = backup.filter(|b| !twice && Path::new(b).is_dir());
        let opened = self
            .recorder
            .set_storage_paths(primary.to_owned(), there.map(str::to_owned));
        if let Err(e) = opened {
            self.push_banner("CRITICAL", BANNER_FOLDER, &e);
        } else if twice {
            self.push_banner(
                "CRITICAL",
                BANNER_FOLDER,
                "The backup folder was the same as the recording folder. Takes go to ONE DRIVE ONLY until you pick another backup folder in Settings, Storage",
            );
        } else if let Some(b) = backup.filter(|_| there.is_none()) {
            self.push_banner(
                "CRITICAL",
                BANNER_FOLDER,
                &format!("Backup folder {b} is not connected. Takes go to ONE DRIVE ONLY until you reconnect it and restart, or pick a folder in Settings, Storage"),
            );
        }
    }
}

#[cfg(test)]
#[path = "take_journal_tests.rs"]
mod tests;
