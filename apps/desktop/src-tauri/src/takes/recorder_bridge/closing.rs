//! STOP: close the files, and choose the copy to use.

use super::health::LateFile;
use super::{ActiveRecording, DiskRecorder, RecordedTakeSummary, BACKUP_PATIENCE, STOP_PATIENCE};
use crate::takes::drive_writer::{DriveWriter, Part};
use crate::takes::take_parts;
use std::sync::Arc;
use std::time::Instant;

/// The files of the take on a drive, and how many frames of it the drive has or still gets.
pub(super) fn files_of(d: &DriveWriter) -> (Vec<Part>, u64) {
    let s = &d.status;
    let mut parts = s.parts();
    if parts.is_empty() {
        parts.push(Part {
            path: d.path.clone(),
            first: 0,
            frames: 0,
            whole: false,
        });
    }
    let (closed, trying) = (s.is_closed(), s.is_trying());
    let mut all = s.written();
    if !closed && s.error().is_none() {
        all += s.waiting();
    }
    if let Some(last) = parts.last_mut().filter(|_| !closed && !trying) {
        last.frames = all.saturating_sub(last.first);
    }
    if parts.len() > 1 {
        parts.retain(|p| p.frames > 0);
    }
    let in_files = take_parts::length(&parts);
    (parts, all.max(in_files))
}

/// The note, and where there is more of this take than the list shows.
pub(super) fn with_the_rest(
    note: Option<String>,
    chosen: Option<&DriveWriter>,
    others: &[Part],
    use_backup: bool,
    sample_rate: u32,
) -> Option<String> {
    let mut all: Vec<String> = note.into_iter().collect();
    let status = chosen.map(|d| &d.status);
    if let Some(s) = status.filter(|s| s.is_trying()) {
        let secs = s.waiting() as f64 / f64::from(sample_rate.max(1));
        all.push(format!("AT STOP {secs:.1} s WERE NOT ON THE DRIVE YET"));
    }
    if let Some(t) = status.and_then(|s| s.trouble()).filter(|_| use_backup) {
        all.push(format!("BACKUP DRIVE FAILED TOO ({})", t.why));
    }
    let split = others.len() > 1 || status.is_some_and(|s| s.trouble().is_some());
    if split && take_parts::length(others) > 0 {
        let drive = if use_backup { "main" } else { "backup" };
        let names = take_parts::names(others);
        all.push(format!("the {drive} drive has it as {names}"));
    }
    (!all.is_empty()).then(|| all.join("; "))
}

/// What one drive has of the take at STOP.
struct Copy<'a> {
    drive: Option<&'a DriveWriter>,
    parts: Vec<Part>,
    /// Frames the drive has, or still gets.
    frames: u64,
    /// All of it in one closed file.
    whole: bool,
    /// Closed without an error, in however many files.
    done: bool,
}

impl<'a> Copy<'a> {
    fn of(drive: Option<&'a DriveWriter>, whole: bool) -> Self {
        let done = drive.is_some_and(|d| d.status.is_closed() && d.status.error().is_none());
        let (parts, frames) = drive.map(files_of).unwrap_or_default();
        Self {
            drive,
            parts,
            frames,
            whole,
            done,
        }
    }

    /// Is this backup the copy to use?
    fn beats(&self, main: &Self) -> bool {
        // Sound on a drive that is done is worth more than as much that still waits for one.
        let surer = self.done && !main.done;
        !main.whole
            && (self.whole
                || self.frames > main.frames
                || surer && self.frames == main.frames && self.frames > 0)
    }

    fn has_error(&self) -> bool {
        self.drive.is_none_or(|d| d.status.error().is_some())
    }
}

/// Wait until the take is on the drive in one piece.
fn is_whole(drive: Option<&DriveWriter>, until: Instant) -> bool {
    drive.is_some_and(|d| {
        let left = until.saturating_duration_since(Instant::now());
        d.status.wait_closed(left) && d.status.error().is_none() && d.status.parts().len() < 2
    })
}

impl ActiveRecording {
    fn secs(&self, frames: u64) -> f64 {
        frames as f64 / f64::from(self.sample_rate.max(1))
    }

    /// For the take's notes, if the main drive had a fault.
    fn what_main_did(&self, main: &Copy<'_>, use_backup: bool) -> Option<String> {
        let error = self.status.main.error();
        let trouble = self.status.main.trouble().map(|t| t.why);
        if !use_backup {
            let secs = self.secs(main.frames);
            let early = error.map(|e| format!("RECORDING STOPPED EARLY after {secs:.1} s ({e})"));
            return early.or(trouble.map(|e| format!("MAIN DRIVE FAILED DURING THE TAKE ({e})")));
        }
        let why = error.or(trouble);
        let why = why.as_deref().unwrap_or("it does not answer");
        let good = match main.parts.first() {
            // With parts, the first one is as far as it went well.
            Some(p) if main.done => p.frames,
            _ => self.status.main.written(),
        };
        let secs = self.secs(good);
        Some(format!(
            "MAIN DRIVE FAILED after {secs:.1} s ({why}), this is the backup copy"
        ))
    }

    /// `backup_late` = the backup may still finish the one file it has.
    fn summary(self, main: Copy<'_>, backup: Copy<'_>, backup_late: bool) -> RecordedTakeSummary {
        let use_backup = backup.beats(&main);
        let note = self.what_main_did(&main, use_backup);
        // A whole file is no copy of the first part of another one.
        let in_one = |d: &DriveWriter| d.status.trouble().is_none();
        let second = backup.whole || backup_late && main.drive.is_none_or(in_one);
        let second = second && !use_backup;
        let backup_path = backup.drive.filter(|_| second);
        let backup_path = backup_path.map(|b| b.path.display().to_string());
        let (used, other) = match use_backup {
            true => (backup, main),
            false => (main, backup),
        };
        let note = with_the_rest(note, used.drive, &other.parts, use_backup, self.sample_rate);
        // One file with all of it may be a further one, if the first never got any sound.
        let (path, length, closed) = match used.parts.first() {
            Some(p) => (p.path.clone(), p.frames, p.whole),
            None => (self.main_path.clone(), 0, false),
        };
        let filename = path.file_name().map(|n| n.to_string_lossy().into_owned());
        RecordedTakeSummary {
            file_path: path.display().to_string(),
            filename: filename.unwrap_or_else(|| self.filename.clone()),
            frames_written: used.frames,
            duration_secs: self.secs(length),
            track_count: self.track_count,
            sample_rate: self.sample_rate,
            time_reference: self.time_reference,
            verified: closed && !used.has_error(),
            backup_path,
            backup_failed: self.status.backup.is_some() && !second,
            primary_error: self.status.primary_error(),
            backup_error: self.status.backup_error(),
            note,
            parts: if used.parts.len() > 1 {
                used.parts
            } else {
                Vec::new()
            },
        }
    }
}

impl DiskRecorder {
    /// Close the take's files. Caller MUST detach the live capture feed first.
    ///
    /// Never waits long for a drive that hangs: the other copy is used, and the drive finishes
    /// on its own if it comes back. Write errors do not abort the stop: they are reported in
    /// the summary so the take is still logged and the operator is warned.
    pub fn stop(&mut self) -> Result<Option<RecordedTakeSummary>, String> {
        let Some(mut rec) = self.active.take() else {
            return Ok(None);
        };
        drop(rec.feed.take());
        let (main, backup) = (rec.main.take(), rec.backup.take());
        let (main, backup) = (main.as_ref(), backup.as_ref());
        for d in main.into_iter().chain(backup) {
            d.end();
        }
        let mut until = Instant::now() + STOP_PATIENCE;
        let main_is_whole = is_whole(main, until);
        if main_is_whole {
            until = until.min(Instant::now() + BACKUP_PATIENCE);
        }
        let backup_is_whole = is_whole(backup, until);
        let backup_late = backup.is_some_and(|d| {
            let s = &d.status;
            s.error().is_none() && s.trouble().is_none() && !s.is_closed()
        });
        self.leave_to_finish(main, true, rec.sample_rate);
        self.leave_to_finish(backup, false, rec.sample_rate);
        let main = Copy::of(main, main_is_whole);
        let backup = Copy::of(backup, backup_is_whole);
        Ok(Some(rec.summary(main, backup, backup_late)))
    }

    /// The drive is not done yet and goes on by itself.
    fn leave_to_finish(&mut self, drive: Option<&DriveWriter>, main: bool, sample_rate: u32) {
        if let Some(d) = drive.filter(|d| !d.status.is_closed()) {
            self.late.push(LateFile {
                main,
                path: d.path.clone(),
                sample_rate,
                status: Arc::clone(&d.status),
                since: Instant::now(),
            });
        }
    }
}
