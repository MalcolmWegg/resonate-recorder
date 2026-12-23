//! What survives when the app or the computer stops in the middle of a take.
//!
//! While a take is rolling, a small file (`take-in-progress.json`) in the recording folder
//! describes it. Stopping the take normally removes the file. If it is still there when the
//! folder is next opened, the take was cut off: its WAV header is repaired up to the last
//! audio on disk (primary and backup) and the take is added to the log, clearly marked.
//!
//! The file is locked while recording, so a second copy of the app never "repairs" a take
//! that is still rolling. The lock disappears with the process, however it ended.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use rr_bwf::{needs_recovery, read_metadata, recover_file, RecoveryOptions};

use crate::engine_bridge::DesktopEngine;
use crate::persistence_bridge::{persist_take_and_manifest, save_later};
use crate::tc_clock::{format_duration_hms, local_date_time_strings, local_utc_offset_secs};
use crate::types::TakeDto;

pub const JOURNAL_FILE: &str = "take-in-progress.json";
pub const BANNER_TAKE_RECOVERED: &str = "TAKE_RECOVERED";
pub const BANNER_FOLDER: &str = "REC_FOLDER";

/// The open, locked description of the take being recorded.
pub struct TakeJournal {
    file: File,
    path: PathBuf,
}

impl TakeJournal {
    /// Describe a take that has just started rolling. Safely on disk when this returns.
    pub fn begin(dir: &Path, take: &TakeDto) -> Result<Self, String> {
        let path = dir.join(JOURNAL_FILE);
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        if let Err(TryLockError::WouldBlock) = file.try_lock() {
            return Err("another copy of the app is recording to this folder".into());
        }
        let json = serde_json::to_vec_pretty(take).map_err(|e| e.to_string())?;
        file.set_len(0)
            .and_then(|()| file.write_all(&json))
            .and_then(|()| file.sync_all())
            .map_err(|e| e.to_string())?;
        Ok(Self { file, path })
    }

    /// The take is finished. The description goes once the take is in the log.
    pub fn finish(self) {
        save_later(move || {
            drop(self.file);
            let _ = fs::remove_file(&self.path);
        });
    }

    /// The description left behind by a take that never finished. `None` = nothing was cut off
    /// (or another copy of the app is recording it right now).
    fn left_behind(dir: &Path) -> Option<(Self, Result<TakeDto, String>)> {
        let path = dir.join(JOURNAL_FILE);
        let mut file = OpenOptions::new().read(true).write(true).open(&path).ok()?;
        if let Err(TryLockError::WouldBlock) = file.try_lock() {
            return None;
        }
        let mut text = String::new();
        let take = file
            .seek(SeekFrom::Start(0))
            .and_then(|_| file.read_to_string(&mut text))
            .map_err(|e| e.to_string())
            .and_then(|_| serde_json::from_str(&text).map_err(|e| e.to_string()));
        Some((Self { file, path }, take))
    }
}

/// Make one interrupted WAV whole again and return `(frames, sample rate)` on disk.
fn repair(path: &Path, opts: &RecoveryOptions) -> Result<(u64, u32), String> {
    if !path.is_file() {
        return Err(format!("{} is missing", path.display()));
    }
    if needs_recovery(path).map_err(|e| e.to_string())? {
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
    let copy = backup.as_ref().map(|b| repair(Path::new(b), &opts));
    let (frames, sample_rate) = match repair(Path::new(&primary), &opts) {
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
    /// If the last take in the current recording folder was cut off, repair it, log it and tell
    /// the operator. Returns its ID so the caller can have it hashed and checked.
    pub(crate) fn recover_interrupted_take(&mut self) -> Option<String> {
        let dir = PathBuf::from(self.recorder_primary_dir());
        let (journal, take) = TakeJournal::left_behind(&dir)?;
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
        persist_take_and_manifest(&take, &self.state, &dir);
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
