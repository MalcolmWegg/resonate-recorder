//! How much room the recording drives have, and whether they answer at all.
//!
//! The drives are asked every few seconds on a thread of their own, so a drive that hangs never
//! holds up the recorder or the screen.

use std::collections::HashMap;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::DriveDto;
use crate::drives::drive_identity;
use crate::drives::roll_delivery::{volume_of, Volume};
use crate::system::stay_alive::{keep_doing, lock, start};

/// A recording drive is missing or does not answer.
pub const BANNER_DRIVE_GONE: &str = "DRIVE_GONE";
/// A recording drive is almost full.
pub const BANNER_DRIVE_SPACE: &str = "DRIVE_SPACE";
/// A recording drive is not keeping up; the sound waits in memory.
pub const BANNER_DRIVE_SLOW: &str = "DRIVE_SLOW";

const ASK_EVERY: Duration = Duration::from_secs(4);
const PATIENCE: Duration = Duration::from_secs(2);
/// Drive WARN thresholds.
const MIN_FREE_GB_WARN: f64 = 20.0;
const MIN_REMAINING_SECS_WARN: u64 = 3600;
/// Alerts: minutes left on a drive.
const LOW_MINUTES: u64 = 20;
const VERY_LOW_MINUTES: u64 = 5;

/// Free bytes. `None` = the drive is not there or does not answer.
pub type Room = Option<u64>;

/// How much room, and which drive it is.
type Answer = (Room, Option<Volume>);

pub fn room_on(folder: &Path) -> Room {
    rr_storage::query_disk_space(folder)
        .ok()
        .map(|(free, _)| free)
}

/// Keep asking the recording drives how they are.
pub fn watch(shared: Arc<Mutex<DesktopEngine>>) {
    // A question to a hung drive stays open. Never ask it a second one.
    let mut open: HashMap<PathBuf, Receiver<Answer>> = HashMap::new();
    let mut search = drive_identity::Search::default();
    lock(&shared).copies.known.load();
    keep_doing("drive-space", shared, move |shared| {
        std::thread::sleep(ASK_EVERY);
        let folders = lock(shared).recorder.folders();
        let answers: Option<Vec<_>> = folders
            .into_iter()
            .map(|f| {
                let rx = open.remove(&f).or_else(|| ask(f.clone()))?;
                let answer = match rx.recv_timeout(PATIENCE) {
                    Ok(answer) => answer,
                    Err(RecvTimeoutError::Timeout) => {
                        open.insert(f.clone(), rx);
                        (None, None)
                    }
                    Err(RecvTimeoutError::Disconnected) => (None, None),
                };
                Some((f, answer))
            })
            .collect();
        // A drive that could not even be asked is not a drive that is gone.
        if let Some(answers) = answers {
            let split = |(f, (room, volume)): (PathBuf, Answer)| ((f.clone(), room), (f, volume));
            let (rooms, volumes): (Vec<_>, Vec<_>) = answers.into_iter().map(split).unzip();
            drive_identity::look(shared, &volumes, &mut search);
            lock(shared).drives_answered(rooms);
        }
        ControlFlow::Continue(())
    });
}

/// `None` = the computer has no thread left to ask with.
fn ask(folder: PathBuf) -> Option<Receiver<Answer>> {
    let (tx, rx) = mpsc::channel();
    start("drive-room", move || {
        let _ = tx.send((room_on(&folder), volume_of(&folder)));
    })?;
    Some(rx)
}

/// One line of the drive list. `room` at `bytes_per_sec` gives the recording time left.
pub fn drive_dto(
    main: bool,
    folder: &Path,
    room: Room,
    verified_count: usize,
    bytes_per_sec: u64,
    failed: bool,
) -> DriveDto {
    let (id, role, label) = if main {
        ("drv-primary", "PRIMARY", "PRIMARY REC")
    } else {
        ("drv-backup", "BACKUP", "MIRROR BACKUP")
    };
    let free_gb = room.unwrap_or(0) as f64 / (1024.0 * 1024.0 * 1024.0);
    let left = room.map(|free| free / bytes_per_sec.max(1));
    let status = if failed || room.is_none() {
        "FAULT"
    } else if free_gb < MIN_FREE_GB_WARN || left.is_some_and(|s| s < MIN_REMAINING_SECS_WARN) {
        "WARN"
    } else {
        "OK"
    };
    DriveDto {
        id: id.into(),
        role: role.into(),
        label: label.into(),
        path: folder.display().to_string(),
        volume_guid: format!("LOCAL-{role}"),
        free_gb: (free_gb * 10.0).round() / 10.0,
        remaining_hhmm: left
            .map(|s| format!("{}h {:02}m", s / 3600, (s / 60) % 60))
            .unwrap_or_else(|| "--".into()),
        status: status.into(),
        queue_pct: 0,
        verified_count,
    }
}

impl DesktopEngine {
    /// Fresh answers from the drives: update the list and warn before it is too late.
    pub(crate) fn drives_answered(&mut self, rooms: Vec<(PathBuf, Room)>) {
        let before = self.state.drives.clone();
        self.recorder.set_rooms(rooms);
        self.watch_ejected();
        self.refresh_drives();
        if self.state.drives != before {
            self.bump_state_rev();
        }
        self.warn_about_drives();
    }

    fn warn_about_drives(&mut self) {
        let rooms = self.recorder.rooms();
        let name = |i: usize| if i == 0 { "MAIN" } else { "BACKUP" };
        let missing: Vec<String> = rooms
            .iter()
            .enumerate()
            .filter(|(_, (folder, room))| room.is_none() && !self.is_ejected(folder))
            .map(|(i, (f, _))| {
                let drive = name(i);
                format!(
                    "{drive} DRIVE is not connected or does not answer: {}{}",
                    f.display(),
                    self.copies.known.where_now(f)
                )
            })
            .collect();
        if missing.is_empty() {
            self.clear_banner(BANNER_DRIVE_GONE);
        } else {
            self.push_banner("CRITICAL", BANNER_DRIVE_GONE, &missing.join(". "));
        }

        let rate = self.recording_bytes_per_sec();
        let lowest = rooms
            .iter()
            .enumerate()
            .filter_map(|(i, (f, room))| Some((room.as_ref()? / rate.max(1) / 60, i, f)))
            .min_by_key(|(minutes, ..)| *minutes)
            .filter(|(minutes, ..)| *minutes < LOW_MINUTES);
        match lowest {
            Some((minutes, i, folder)) => {
                let severity = if minutes < VERY_LOW_MINUTES {
                    "CRITICAL"
                } else {
                    "WARNING"
                };
                let left = match minutes {
                    0 => "less than a minute".to_owned(),
                    n => format!("{n} min"),
                };
                let msg = format!(
                    "{} DRIVE ALMOST FULL: {left} of recording left ({})",
                    name(i),
                    folder.display()
                );
                self.push_banner(severity, BANNER_DRIVE_SPACE, &msg);
            }
            None => self.clear_banner(BANNER_DRIVE_SPACE),
        }
    }

    /// Say when a drive is not keeping up, and when it has caught up.
    pub(crate) fn warn_about_slow_drives(&mut self) {
        match self.recorder.behind() {
            Some((severity, msg)) => self.push_banner(severity, BANNER_DRIVE_SLOW, &msg),
            None => self.clear_banner(BANNER_DRIVE_SLOW),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn banner(e: &DesktopEngine, code: &str) -> Option<(String, String)> {
        let b = e.state.banners.iter().find(|b| b.code == code)?;
        Some((b.severity.clone(), b.message.clone()))
    }

    #[test]
    fn a_full_or_missing_drive_is_announced_and_cleared() {
        let mut e = DesktopEngine::new();
        let folder = e.recorder.folders().remove(0);
        let minute = e.recording_bytes_per_sec() * 60;
        let mut tell = |room: Room| {
            e.drives_answered(vec![(folder.clone(), room)]);
            (
                banner(&e, BANNER_DRIVE_GONE),
                banner(&e, BANNER_DRIVE_SPACE),
                e.state.drives[0].status.clone(),
                e.state_rev,
            )
        };
        let (gone, space, status, rev) = tell(Some(minute * 6000));
        assert!(gone.is_none() && space.is_none() && status == "OK");
        let (_, space, ..) = tell(Some(minute * 12 + 5));
        let (severity, msg) = space.expect("warned");
        assert!(severity == "WARNING" && msg.starts_with("MAIN DRIVE ALMOST FULL: 12 min"));
        let (_, space, _, rev2) = tell(Some(minute * 3));
        assert_eq!(space.expect("warned").0, "CRITICAL");
        assert!(rev2 > rev, "the screen reads the new numbers");
        let (gone, space, status, _) = tell(None);
        assert!(gone.is_some_and(|(s, _)| s == "CRITICAL") && space.is_none());
        assert_eq!(status, "FAULT");
        let (gone, space, ..) = tell(Some(minute * 6000));
        assert!(gone.is_none() && space.is_none());
    }
}
