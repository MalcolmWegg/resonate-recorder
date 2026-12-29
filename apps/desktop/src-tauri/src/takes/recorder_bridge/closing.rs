//! STOP: close the files, and choose the copy to use.

use super::health::LateFile;
use super::{DiskRecorder, RecordedTakeSummary, BACKUP_PATIENCE, STOP_PATIENCE};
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

impl DiskRecorder {
    /// Close the take's files. Caller MUST detach the live capture feed first.
    ///
    /// Never waits long for a drive that hangs: the other copy is used, and the drive finishes
    /// on its own if it comes back. Write errors do not abort the stop: they are reported in
    /// the summary so the take is still logged and the operator is warned.
    pub fn stop(&mut self) -> Result<Option<RecordedTakeSummary>, String> {
        let Some(rec) = self.active.take() else {
            return Ok(None);
        };
        drop(rec.feed);
        for d in [&rec.main, &rec.backup].into_iter().flatten() {
            d.end();
        }
        let until = Instant::now() + STOP_PATIENCE;
        let whole = |d: &Option<DriveWriter>, until: Instant| {
            d.as_ref().is_some_and(|d| {
                let left = until.saturating_duration_since(Instant::now());
                d.status.wait_closed(left)
                    && d.status.error().is_none()
                    && d.status.parts().len() < 2
            })
        };
        let main_ok = whole(&rec.main, until);
        let until = if main_ok {
            until.min(Instant::now() + BACKUP_PATIENCE)
        } else {
            until
        };
        let backup_ok = whole(&rec.backup, until);

        // It may still finish the one file it has.
        let backup_late = rec.backup.as_ref().is_some_and(|d| {
            let s = &d.status;
            s.error().is_none() && s.trouble().is_none() && !s.is_closed()
        });
        for (main, d) in [(true, &rec.main), (false, &rec.backup)] {
            if let Some(d) = d.as_ref().filter(|d| !d.status.is_closed()) {
                self.late.push(LateFile {
                    main,
                    path: d.path.clone(),
                    sample_rate: rec.sample_rate,
                    status: Arc::clone(&d.status),
                    since: Instant::now(),
                });
            }
        }

        let (main_parts, main_frames) = rec.main.as_ref().map(files_of).unwrap_or_default();
        let (backup_parts, backup_frames) = rec.backup.as_ref().map(files_of).unwrap_or_default();
        let secs = |n: u64| n as f64 / f64::from(rec.sample_rate.max(1));
        let done = |d: &Option<DriveWriter>| {
            let done = |d: &DriveWriter| d.status.is_closed() && d.status.error().is_none();
            d.as_ref().is_some_and(done)
        };
        // Sound on a drive that is done is worth more than as much that still waits for one.
        let surer = done(&rec.backup) && !done(&rec.main);
        let use_backup = !main_ok
            && (backup_ok
                || backup_frames > main_frames
                || surer && backup_frames == main_frames && backup_frames > 0);
        let (parts, others) = match use_backup {
            true => (backup_parts, main_parts),
            false => (main_parts, backup_parts),
        };
        let main_error = rec.status.main.error();
        let main_trouble = rec.status.main.trouble().map(|t| t.why);
        let why = main_error.as_deref().or(main_trouble.as_deref());
        let why = why.unwrap_or("it does not answer");
        let note = if use_backup {
            Some(format!(
                "MAIN DRIVE FAILED after {:.1} s ({why}), this is the backup copy",
                secs(match others.first() {
                    // With parts, the first one is as far as it went well.
                    Some(p) if done(&rec.main) => p.frames,
                    _ => rec.status.main.written(),
                })
            ))
        } else {
            let early = main_error.as_ref().map(|e| {
                format!(
                    "RECORDING STOPPED EARLY after {:.1} s ({e})",
                    secs(main_frames)
                )
            });
            early.or(main_trouble.map(|e| format!("MAIN DRIVE FAILED DURING THE TAKE ({e})")))
        };
        let chosen = match use_backup {
            true => rec.backup.as_ref(),
            false => rec.main.as_ref(),
        };
        let note = with_the_rest(note, chosen, &others, use_backup, rec.sample_rate);
        let frames_written = if use_backup {
            backup_frames
        } else {
            main_frames
        };
        // One file with all of it may be a further one, if the first never got any sound.
        let (path, length, closed) = match parts.first() {
            Some(p) => (p.path.clone(), p.frames, p.whole),
            None => (rec.main_path.clone(), 0, false),
        };
        let filename = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let in_one = |d: &DriveWriter| d.status.trouble().is_none();
        let second = rec.backup.as_ref().filter(|_| !use_backup);
        // A whole file is no copy of the first part of another one.
        let backup_late = backup_late && rec.main.as_ref().is_none_or(in_one);
        Ok(Some(RecordedTakeSummary {
            file_path: path.display().to_string(),
            filename: filename.unwrap_or(rec.filename),
            frames_written,
            duration_secs: secs(length),
            track_count: rec.track_count,
            sample_rate: rec.sample_rate,
            time_reference: rec.time_reference,
            verified: closed && chosen.is_some_and(|d| d.status.error().is_none()),
            backup_path: second
                .filter(|_| backup_ok || backup_late)
                .map(|b| b.path.display().to_string()),
            backup_failed: rec.status.backup.is_some()
                && (use_backup || !(backup_ok || backup_late)),
            primary_error: rec.status.primary_error(),
            backup_error: rec.status.backup_error(),
            note,
            parts: if parts.len() > 1 { parts } else { Vec::new() },
        }))
    }
}
