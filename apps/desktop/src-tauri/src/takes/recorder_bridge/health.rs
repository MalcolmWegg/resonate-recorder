//! What the drives say about the take while it rolls, and after STOP.

use super::{DiskRecorder, CLOSE_PATIENCE, LIST_PATIENCE, SLOW_SECS};
use crate::takes::drive_writer::{DriveStatus, DriveWriter};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What a drive with an error does now, as a sentence.
pub(super) fn still_going(which: &str, d: &DriveStatus) -> Option<String> {
    let t = d.trouble()?;
    Some(match t.goes_on_in {
        Some(name) => format!(
            "{which} DRIVE FAILED ({}). The take goes on in a further file on it: {name}",
            t.why
        ),
        None => format!(
            "{which} DRIVE FAILED ({}). Trying every second to go on in a further file on it. The sound waits in memory",
            t.why
        ),
    })
}

/// Live health of the active recording.
pub struct RecorderStatus {
    pub(super) main: Arc<DriveStatus>,
    pub(super) backup: Option<Arc<DriveStatus>>,
}

/// A file its drive had not finished when the take was stopped.
pub(super) struct LateFile {
    pub(super) main: bool,
    pub(super) path: PathBuf,
    pub(super) sample_rate: u32,
    pub(super) status: Arc<DriveStatus>,
    pub(super) since: Instant,
}

impl RecorderStatus {
    /// Frames safely handed to a drive.
    pub fn frames_written(&self) -> u64 {
        let backup = self.backup.as_ref().map_or(0, |b| b.written());
        self.main.written().max(backup)
    }
    pub fn primary_error(&self) -> Option<String> {
        let Some(e) = self.main.error() else {
            return still_going("MAIN", &self.main);
        };
        Some(match &self.backup {
            Some(b) if b.error().is_none() => {
                format!("MAIN DRIVE STOPPED RECORDING ({e}). The take goes on on the backup drive")
            }
            _ => format!("MAIN DRIVE STOPPED RECORDING ({e}) and there is no backup"),
        })
    }
    pub fn backup_error(&self) -> Option<String> {
        let backup = self.backup.as_ref()?;
        let Some(e) = backup.error() else {
            return still_going("BACKUP", backup);
        };
        Some(match self.main.error() {
            None => {
                format!("BACKUP DRIVE STOPPED RECORDING ({e}). The take goes on on the main drive")
            }
            Some(_) => format!("BACKUP DRIVE STOPPED RECORDING ({e})"),
        })
    }
}

impl DiskRecorder {
    /// The drive that is not keeping up, as an alert: `(severity, message)`.
    pub fn behind(&mut self) -> Option<(&'static str, String)> {
        // One that came back with a further file is remembered until that is in the take list.
        self.late.retain(|l| {
            let is_new = l.since.elapsed() < LIST_PATIENCE && l.status.parts().len() > 1;
            !l.status.is_closed() || is_new
        });
        if let Some(a) = &self.active {
            // Right after REC the pre-roll is still on its way to the drives.
            if a.started.elapsed() < Duration::from_secs(5) {
                return None;
            }
            let secs = |d: &Option<DriveWriter>| {
                let s = &d.as_ref()?.status;
                let secs = s.waiting() / u64::from(a.sample_rate.max(1));
                (secs >= SLOW_SECS && s.error().is_none() && !s.is_trying()).then_some(secs)
            };
            let (severity, drive, secs, other) = match (secs(&a.main), secs(&a.backup)) {
                (Some(m), Some(b)) => ("CRITICAL", "BOTH DRIVES ARE", m.max(b), ""),
                (Some(m), None) => ("CRITICAL", "MAIN DRIVE IS", m, ""),
                (None, Some(b)) => ("WARNING", "BACKUP DRIVE IS", b, " The main drive is fine."),
                (None, None) => return None,
            };
            return Some((
                severity,
                format!("{drive} SLOW OR NOT ANSWERING: {secs} s of sound waiting in memory, nothing is lost so far.{other}"),
            ));
        }
        let busy = |l: &&LateFile| !l.status.is_closed() && l.status.error().is_none();
        let l = self.late.iter().find(busy)?;
        let (severity, drive) = if l.main {
            ("CRITICAL", "MAIN")
        } else {
            ("WARNING", "BACKUP")
        };
        let secs = l.status.waiting() / u64::from(l.sample_rate.max(1));
        if l.status.is_trying() {
            let text = format!("{drive} DRIVE FAILED AND {secs} s OF THE LAST TAKE ARE NOT ON IT YET. They are saved if it comes back within a minute. Keep the app open");
            return Some((severity, text));
        }
        Some((
            severity,
            format!("{drive} DRIVE IS STILL WRITING THE LAST TAKE ({secs} s to go). Keep it connected and the app open"),
        ))
    }

    /// Files of `paths` that their drives are still working on, or were a moment ago.
    pub fn still_writing(&self, paths: &[&str]) -> Vec<Arc<DriveStatus>> {
        self.late
            .iter()
            .filter(|l| {
                let parts = l.status.parts();
                let has = |p: &Path| p == l.path || parts.iter().any(|part| part.path == p);
                paths.iter().any(|p| has(Path::new(p)))
            })
            .map(|l| Arc::clone(&l.status))
            .collect()
    }

    /// Closing the app now would cut off a file. Not forever: the drive may be dead.
    pub fn must_stay_open(&self) -> bool {
        self.late
            .iter()
            .any(|l| !l.status.is_closed() && l.since.elapsed() < CLOSE_PATIENCE)
    }
}
