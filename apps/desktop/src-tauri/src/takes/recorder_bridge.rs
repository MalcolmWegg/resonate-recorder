//! The take on disk: crash-safe polyphonic BWF `.WAV` files (`rr-bwf`) on the main drive and,
//! if there is one, the backup drive. Each drive works on its own (`drive_writer`), so either
//! can fail without hurting the other copy.
//!
//! Every failure is surfaced through [`RecorderStatus`] so the UI can raise banners while the
//! take is still rolling.

mod closing;

mod opening;
pub(super) use opening::files_like;

mod health;
use health::LateFile;
pub use health::RecorderStatus;

mod folders;
use folders::default_primary_dir;
pub(crate) use folders::{fits_windows, same_folder};

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::audio::input_route::UNPATCHED_SRC;
use crate::cart::types::FullStateDto;
use crate::drives::drive_space::Room;
use crate::takes::drive_writer::{DriveWriter, Part, TakeFeed};

/// How long STOP waits for a drive before it leaves the drive to finish on its own.
const STOP_PATIENCE: Duration = Duration::from_secs(4);
/// … and for the backup once the main file is closed.
const BACKUP_PATIENCE: Duration = Duration::from_secs(1);
/// How long REC waits for a drive that does not answer while the other one does. A take that
/// starts late is worse than one without a backup.
const START_PATIENCE: Duration = Duration::from_secs(3);
/// … and if there is no other drive (a sleeping hard disk needs a while to spin up).
const ONLY_DRIVE_PATIENCE: Duration = Duration::from_secs(15);
/// Names to try if there are files the list of names did not show. After that a drive that still
/// has one is left out.
const NAMES_TO_TRY: usize = 20;
/// Sound waiting in memory before the operator is told that a drive is slow.
const SLOW_SECS: u64 = 3;
/// Closing the app is refused for this long while a drive still has sound to write.
const CLOSE_PATIENCE: Duration = Duration::from_secs(60);
/// How long the drives of stopped takes are remembered for `take_parts::list_late_parts`.
const LIST_PATIENCE: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoragePathsDto {
    pub primary_dir: String,
    pub backup_dir: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RecordedTakeSummary {
    /// The copy to use: the main file, or the backup if the main drive let the take down.
    pub file_path: String,
    pub filename: String,
    /// Of the whole take, in however many files it is.
    pub frames_written: u64,
    /// Length of that file.
    pub duration_secs: f64,
    pub track_count: usize,
    pub sample_rate: u32,
    pub time_reference: u64,
    /// That copy is complete and closed.
    pub verified: bool,
    /// The second copy, if it is complete (or still being written without trouble).
    pub backup_path: Option<String>,
    /// There should have been a second complete copy, but there is not.
    pub backup_failed: bool,
    pub primary_error: Option<String>,
    pub backup_error: Option<String>,
    /// For the take's notes: what a drive did to it.
    pub note: Option<String>,
    /// The files of the take if no drive has it in one. Empty = it is the one above.
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone)]
pub struct RecordStartParams {
    pub project: String,
    pub roll: String,
    pub scene: String,
    pub take: u32,
    pub wild_track: bool,
    pub notes: String,
    pub fps: String,
    pub sample_rate: u32,
    pub bit_depth: u16,
    pub input_channels: usize,
    /// `(track number, name, role, source channel)`; source `UNPATCHED_SRC` = silence.
    pub armed_tracks: Vec<(u16, String, String, usize)>,
    pub utc_offset_secs: i64,
    /// The file begins this long before REC was pressed.
    pub pre_roll_secs: u8,
    /// User bits for iXML `UBITS` (`"12 22 26 00"`).
    pub user_bits: String,
}

struct ActiveRecording {
    main_path: PathBuf,
    main: Option<DriveWriter>,
    backup: Option<DriveWriter>,
    /// Virtual/demo signal path only (live, the capture worker has it).
    feed: Option<TakeFeed>,
    filename: String,
    sample_rate: u32,
    track_count: usize,
    /// The ID inside its files.
    file_uid: String,
    status: Arc<RecorderStatus>,
    time_reference: u64,
    started: Instant,
}

/// Manages the recording folders and the files of the take that is rolling.
pub struct DiskRecorder {
    primary_dir: PathBuf,
    backup_dir: Option<PathBuf>,
    /// What each folder's drive last said about its free space.
    rooms: Vec<(PathBuf, Room)>,
    active: Option<ActiveRecording>,
    late: Vec<LateFile>,
}

impl Default for DiskRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl DiskRecorder {
    pub fn new() -> Self {
        Self {
            primary_dir: default_primary_dir(),
            backup_dir: None,
            rooms: Vec::new(),
            active: None,
            late: Vec::new(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// `(primary, backup, file name, track count)` of the active recording.
    pub fn active_files(&self) -> Option<(String, Option<String>, String, usize)> {
        self.active.as_ref().map(|a| {
            (
                a.main_path.display().to_string(),
                a.backup.as_ref().map(|b| b.path.display().to_string()),
                a.filename.clone(),
                a.track_count,
            )
        })
    }

    /// The ID inside the files of the active recording.
    pub fn active_uid(&self) -> Option<&str> {
        self.active.as_ref().map(|a| a.file_uid.as_str())
    }

    /// The main drive took the rolling take's file.
    pub fn main_is_open(&self) -> bool {
        self.active.as_ref().is_some_and(|a| a.main.is_some())
    }

    /// Health of the active recording (`None` when idle).
    pub fn active_status(&self) -> Option<Arc<RecorderStatus>> {
        self.active.as_ref().map(|a| Arc::clone(&a.status))
    }

    /// Set the BEXT `TimeReference` of the active take and the marker at the end of its pre-roll
    /// (applied by the drives' own threads).
    pub fn set_start(&mut self, samples_since_midnight: u64, pre_roll_frames: u64) {
        let pre_roll = u32::try_from(pre_roll_frames).unwrap_or(0);
        if let Some(ref mut a) = self.active {
            a.time_reference = samples_since_midnight;
            for d in [&a.main, &a.backup].into_iter().flatten() {
                d.set_start(samples_since_midnight, pre_roll);
            }
        }
    }

    /// Virtual/demo signal path only: frames come from [`Self::try_push_frames`].
    pub fn keep_feed(&mut self, feed: TakeFeed) {
        if let Some(a) = self.active.as_mut() {
            a.feed = Some(feed);
        }
    }

    pub fn try_push_frames(&mut self, frames: Vec<f32>) {
        if let Some(feed) = self.active.as_mut().and_then(|a| a.feed.as_mut()) {
            feed.push(frames);
        }
    }
}

/// Build recording parameters from the cart state. `live` = Some((channels, sample_rate))
/// when a hardware stream is running; otherwise the virtual signal (one channel per armed
/// track, in order) is recorded.
pub fn build_start_params(
    state: &FullStateDto,
    live: Option<(usize, u32)>,
    utc_offset_secs: i64,
) -> RecordStartParams {
    let armed: Vec<(u16, String, String, usize)> = state
        .tracks
        .iter()
        .filter(|t| t.armed && !t.ltc_channel)
        .enumerate()
        .map(|(i, t)| {
            let src = match live {
                Some(_) => t.input_source.unwrap_or(UNPATCHED_SRC),
                None => i,
            };
            (t.number as u16, t.name.clone(), t.role.clone(), src)
        })
        .collect();
    let (input_channels, sample_rate) = match live {
        Some((ch, sr)) if ch > 0 && sr >= 8_000 => (ch, sr),
        _ => (armed.len().max(1), state.sample_rate),
    };
    RecordStartParams {
        project: state.project.clone(),
        roll: state.roll.clone(),
        scene: state.scene.clone(),
        take: state.take,
        wild_track: state.wild_armed,
        notes: state.notes.clone(),
        fps: state.fps.clone(),
        sample_rate,
        bit_depth: state.bit_depth,
        input_channels,
        armed_tracks: armed,
        utc_offset_secs,
        pre_roll_secs: live.map_or(0, |_| state.pre_roll_secs),
        user_bits: state.user_bits.clone(),
    }
}

/// Bytes per second written per drive for the given format.
pub fn bytes_per_sec(sample_rate: u32, bit_depth: u16, tracks: usize) -> u64 {
    let bytes = match bit_depth {
        16 => 2,
        32 => 4,
        _ => 3,
    };
    u64::from(sample_rate) * bytes * tracks.max(1) as u64
}

#[cfg(test)]
#[path = "recorder_bridge_tests.rs"]
mod tests;
