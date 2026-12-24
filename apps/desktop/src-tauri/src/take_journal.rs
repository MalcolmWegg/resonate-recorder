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

use rr_bwf::{needs_recovery, read_metadata, recover_file, RecoveryOptions};

use crate::engine_bridge::DesktopEngine;
use crate::persistence_bridge::{persist_take_and_manifest, save_later};
use crate::tc_clock::{format_duration_hms, local_date_time_strings, local_utc_offset_secs};
use crate::types::TakeDto;

pub const JOURNAL_FILE: &str = "take-in-progress.json";
pub const BANNER_TAKE_RECOVERED: &str = "TAKE_RECOVERED";
pub const BANNER_FOLDER: &str = "REC_FOLDER";

/// Takes that can wait for the log at once. The next one is told it has no description.
const JOURNAL_FILES: usize = 20;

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

/// The open, locked description of the take being recorded.
pub struct TakeJournal {
    file: File,
    name: Name,
}

impl TakeJournal {
    /// Describe a take that has just started rolling. Safely on disk when this returns.
    pub fn begin(dir: &Path, take: &TakeDto) -> Result<Self, String> {
        let name = journal_paths(dir)
            .find_map(Name::take)
            .ok_or("too many takes are still waiting for the drive")?;
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&name.0)
            .map_err(|e| e.to_string())?;
        if let Err(TryLockError::WouldBlock) = file.try_lock() {
            return Err("another copy of the app is recording to this folder".into());
        }
        let json = serde_json::to_vec_pretty(take).map_err(|e| e.to_string())?;
        file.set_len(0)
            .and_then(|()| file.write_all(&json))
            .and_then(|()| file.sync_all())
            .map_err(|e| e.to_string())?;
        Ok(Self { file, name })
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
    fn left_behind(dir: &Path) -> Vec<(Self, Result<TakeDto, String>)> {
        let mut paths: Vec<PathBuf> = journal_paths(dir).filter(|p| p.is_file()).collect();
        paths.sort_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok());
        paths.into_iter().filter_map(Self::read_back).collect()
    }

    fn read_back(path: PathBuf) -> Option<(Self, Result<TakeDto, String>)> {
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

/// Make one interrupted WAV whole again and return `(frames, sample rate)` on disk.
fn repair(path: &Path, opts: &RecoveryOptions, broken: bool) -> Result<(u64, u32), String> {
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

/// Repair the files of `take` and fill in what is only known afterwards.
fn repair_take(take: &mut TakeDto) -> Result<(), String> {
    let offset = local_utc_offset_secs();
    let (date, time) = local_date_time_strings(offset);
    let opts = RecoveryOptions {
        recorder_id: "Resonate Recorder".into(),
        date,
        time,
        ..RecoveryOptions::default()
    };
    let primary = take.file_path.clone().unwrap_or_default();
    let backup = take.backup_path.clone();
    // One copy may look whole by chance. The repair leaves a line in the file, so both get it
    // or they would no longer be the same.
    let broken = [Some(&primary), backup.as_ref()]
        .into_iter()
        .flatten()
        .any(|p| needs_recovery(p).unwrap_or(false));
    let copy = backup.as_ref().map(|b| repair(Path::new(b), &opts, broken));
    let (frames, sample_rate) = match repair(Path::new(&primary), &opts, broken) {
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
            .filter_map(|(journal, take)| self.recover_take(&dir, journal, take))
            .collect()
    }

    fn recover_take(
        &mut self,
        dir: &Path,
        journal: TakeJournal,
        take: Result<TakeDto, String>,
    ) -> Option<String> {
        let mut take = match take {
            Ok(t) => t,
            Err(_) => {
                self.push_banner(
                    "CRITICAL",
                    BANNER_TAKE_RECOVERED,
                    &format!("A take was cut off when the app or computer stopped, and its details could not be read. Check the newest file in {}", dir.display()),
                );
                journal.finish();
                return None;
            }
        };
        if self
            .state
            .takes
            .iter()
            .any(|t| t.file_path == take.file_path)
        {
            // Stopped and logged; only the clean-up was missed.
            journal.finish();
            return None;
        }
        let name = format!("Scene {} take {}", take.scene, take.take);
        if let Err(e) = repair_take(&mut take) {
            self.push_banner(
                "CRITICAL",
                BANNER_TAKE_RECOVERED,
                &format!("{name} was cut off when the app or computer stopped and could not be repaired: {e} ({})", take.filename),
            );
            // The description stays, so the next start tries again.
            return None;
        }
        let secs = take.duration_secs;
        take.notes = join_notes(
            &take.notes,
            &format!("TAKE CUT OFF when the app or computer stopped, {secs:.1} s saved"),
        );
        take.id = self.next_take_id();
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
        let id = take.id.clone();
        self.state.takes.insert(0, take.clone());
        persist_take_and_manifest(&take, &self.state, dir);
        journal.finish();
        Some(id)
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
        let there = backup.filter(|b| Path::new(b).is_dir());
        let opened = self
            .recorder
            .set_storage_paths(primary.to_owned(), there.map(str::to_owned));
        if let Err(e) = opened {
            self.push_banner("CRITICAL", BANNER_FOLDER, &e);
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
