//! The take on disk: crash-safe polyphonic BWF `.WAV` files (`rr-bwf`) on the main drive and,
//! if there is one, the backup drive. Each drive works on its own (`drive_writer`), so either
//! can fail without hurting the other copy.
//!
//! Every failure is surfaced through [`RecorderStatus`] so the UI can raise banners while the
//! take is still rolling.

use rr_bwf::{sanitize_component, CueChunk, SampleFormat, WavFormat, WriterConfig};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::audio::input_route::UNPATCHED_SRC;
use crate::cart::types::{DriveDto, FullStateDto};
use crate::drives::drive_space::{drive_dto, room_on, Room};
use crate::takes::drive_writer::{
    ChannelMap, DriveStatus, DriveWriter, NotOpened, OpeningDrive, Part, TakeFeed,
};
use crate::takes::recorder_meta::{build_bwf_metadata, take_file_name};
use crate::takes::take_parts;
use crate::timecode::tc_clock::{parse_frame_rate, tc_day_samples};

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

/// Live health of the active recording.
pub struct RecorderStatus {
    main: Arc<DriveStatus>,
    backup: Option<Arc<DriveStatus>>,
}

/// What a drive with an error does now, as a sentence.
fn still_going(which: &str, d: &DriveStatus) -> Option<String> {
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

/// A file its drive had not finished when the take was stopped.
struct LateFile {
    main: bool,
    path: PathBuf,
    sample_rate: u32,
    status: Arc<DriveStatus>,
    since: Instant,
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

    pub fn storage_paths(&self) -> StoragePathsDto {
        StoragePathsDto {
            primary_dir: self.primary_dir.display().to_string(),
            backup_dir: self.backup_dir.as_ref().map(|p| p.display().to_string()),
        }
    }

    pub fn set_storage_paths(
        &mut self,
        primary_dir: String,
        backup_dir: Option<String>,
    ) -> Result<StoragePathsDto, String> {
        if self.active.is_some() {
            return Err("Live-Roll Lock: cannot change recording folders while recording".into());
        }
        let trimmed = primary_dir.trim();
        if trimmed.is_empty() {
            return Err("Primary recording directory cannot be empty".into());
        }
        let folders = std::iter::once(trimmed).chain(backup_dir.as_deref().map(str::trim));
        for f in folders {
            fits_windows(f)?;
        }
        let primary = PathBuf::from(trimmed);
        std::fs::create_dir_all(&primary)
            .map_err(|e| format!("Cannot access primary dir '{}': {e}", primary.display()))?;
        let backup = match backup_dir.as_deref().map(str::trim) {
            Some(b) if !b.is_empty() => {
                let bp = PathBuf::from(b);
                std::fs::create_dir_all(&bp)
                    .map_err(|e| format!("Cannot access backup dir '{}': {e}", bp.display()))?;
                Some(bp)
            }
            _ => None,
        };
        if backup.as_deref().is_some_and(|b| same_folder(&primary, b)) {
            return Err("The backup folder is the same as the recording folder. Pick another one, best on another drive".into());
        }
        self.primary_dir = primary;
        self.backup_dir = backup;
        self.rooms.clear();
        Ok(self.storage_paths())
    }

    /// The recording folders, main first.
    pub fn folders(&self) -> Vec<PathBuf> {
        let main = std::iter::once(&self.primary_dir);
        main.chain(self.backup_dir.as_ref()).cloned().collect()
    }

    pub fn set_rooms(&mut self, rooms: Vec<(PathBuf, Room)>) {
        self.rooms = rooms;
    }

    /// Free space per folder, main first. Asks the drive only if nobody has yet.
    pub fn rooms(&mut self) -> Vec<(PathBuf, Room)> {
        let known = |f: &PathBuf| self.rooms.iter().find(|(k, _)| k == f).map(|(_, r)| *r);
        self.rooms = self
            .folders()
            .into_iter()
            .map(|f| {
                let room = known(&f).unwrap_or_else(|| room_on(&f));
                (f, room)
            })
            .collect();
        self.rooms.clone()
    }

    /// Free space and record time left at `bytes_per_sec`, per drive.
    /// `read_back` = takes read back without a fault on the main drive and on the backup.
    pub fn build_drive_dtos(&mut self, read_back: [usize; 2], bytes_per_sec: u64) -> Vec<DriveDto> {
        let status = self.active_status();
        let failed = |main: bool| {
            status.as_ref().is_some_and(|s| {
                let drive = if main {
                    Some(&s.main)
                } else {
                    s.backup.as_ref()
                };
                drive.is_some_and(|d| d.error().is_some() || d.trouble().is_some())
            })
        };
        self.rooms()
            .iter()
            .enumerate()
            .map(|(i, (folder, room))| {
                let main = i == 0;
                drive_dto(
                    main,
                    folder,
                    *room,
                    read_back[usize::from(!main)],
                    bytes_per_sec,
                    failed(main),
                )
            })
            .collect()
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

    /// Open the take's file on the main and the backup drive, under one name that is free on
    /// both. Returns the feed for the live sound. One working drive is enough to roll.
    pub fn start(&mut self, params: RecordStartParams) -> Result<TakeFeed, String> {
        if self.active.is_some() {
            return Err("Disk recorder is already active".into());
        }
        if params.armed_tracks.is_empty() {
            return Err("No tracks armed — arm at least one track before recording".into());
        }
        let track_count = params.armed_tracks.len();
        let sample_rate = params.sample_rate.max(8_000);
        let sample_fmt = match params.bit_depth {
            16 => SampleFormat::Pcm16,
            32 => SampleFormat::Float32,
            _ => SampleFormat::Pcm24,
        };
        let wav_format = WavFormat::new(track_count as u16, sample_rate, sample_fmt)
            .map_err(|e| format!("Invalid WAV format: {e}"))?;
        let (bext, ixml) = build_bwf_metadata(&params, sample_rate, &wav_format);
        let file_uid = ixml.file_uid.clone();
        let mut config = WriterConfig::new(wav_format, bext, ixml);
        // Forced onto the drive every second, so a power cut costs no more than that. Slow drives
        // only hold up their own thread.
        config.flush_interval_secs = 1;
        // "REC START" where REC was pressed. `set_start` puts it on the exact frame.
        config.cues = (params.pre_roll_secs > 0)
            .then(|| CueChunk::pre_roll_marker(u32::from(params.pre_roll_secs) * sample_rate));
        let sources: Vec<usize> = params.armed_tracks.iter().map(|t| t.3).collect();
        let map = ChannelMap::new(
            params.input_channels,
            &sources,
            sample_fmt == SampleFormat::Float32,
        );

        let roll = sanitize_component(&params.roll);
        let day = tc_day_samples(parse_frame_rate(&params.fps), sample_rate);
        let open =
            |dir: &PathBuf| OpeningDrive::begin(dir.join(&roll), config.clone(), map.clone(), day);
        let started = Instant::now();
        let soon = started + START_PATIENCE;
        let main = open(&self.primary_dir);
        let backup = self.backup_dir.as_ref().map(open);
        let backup = backup.map(|d| d.and_then(|d| Ok((d.names(soon)?, d))));
        // With no other drive to fall back on, give the main one time to wake up.
        let until = match backup {
            Some(Ok(_)) => soon,
            _ => started + ONLY_DRIVE_PATIENCE,
        };
        let main = main.and_then(|d| Ok((d.names(until)?, d)));

        let until = until.max(Instant::now() + BACKUP_PATIENCE);
        let (filename, main, backup) = open_both(&params, main, backup, until, soon);

        let main_path = self.primary_dir.join(&roll).join(&filename);
        if let (Err(e), None | Some(Err(_))) = (&main, &backup) {
            let and_backup = backup
                .as_ref()
                .and_then(|b| b.as_ref().err())
                .map(|b| format!(" Backup drive: {b}."))
                .unwrap_or_default();
            return Err(format!(
                "Cannot record to '{}': {e}.{and_backup} Pick another folder in Settings, Storage",
                main_path.display()
            ));
        }
        let status_of = |d: &Result<DriveWriter, String>| match d {
            Ok(d) => Arc::clone(&d.status),
            Err(e) => {
                let s = DriveStatus::default();
                s.fail(e.clone());
                Arc::new(s)
            }
        };
        let status = RecorderStatus {
            main: status_of(&main),
            backup: backup.as_ref().map(status_of),
        };
        let (main, backup) = (main.ok(), backup.and_then(Result::ok));
        let feed = TakeFeed::new(main.iter().chain(&backup), sample_rate);
        self.active = Some(ActiveRecording {
            main_path,
            main,
            backup,
            feed: None,
            filename,
            sample_rate,
            track_count,
            file_uid,
            status: Arc::new(status),
            time_reference: 0,
            started,
        });
        Ok(feed)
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

/// The files of the take on a drive, and how many frames of it the drive has or still gets.
fn files_of(d: &DriveWriter) -> (Vec<Part>, u64) {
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
fn with_the_rest(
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

/// The names a drive has, and the drive.
type Asked = Result<(HashSet<String>, OpeningDrive), String>;

/// Open a new file on every drive that answers, under one name that no drive has yet. The lists
/// of names can be wrong (another program, another way to write an accent), so a drive that finds
/// a file of that name after all makes both take the next one. Nothing is ever overwritten.
fn open_both(
    params: &RecordStartParams,
    main: Asked,
    backup: Option<Asked>,
    until_main: Instant,
    soon: Instant,
) -> (
    String,
    Result<DriveWriter, String>,
    Option<Result<DriveWriter, String>>,
) {
    let mut taken = HashSet::new();
    let mut known = |asked: Asked| {
        asked.map(|(names, drive)| {
            taken.extend(names);
            drive
        })
    };
    let mut main = known(main);
    let mut backup = backup.map(&mut known);
    let mut tries = 0;
    loop {
        let name = take_file_name(params, |n| taken.contains(n));
        for d in main.iter().chain(backup.iter().flatten()) {
            d.open(&name);
        }
        let main_is = main.as_ref().ok().map(|d| d.opened(until_main));
        let until = soon.max(Instant::now() + BACKUP_PATIENCE);
        let backup_is = backup.iter().flatten().next().map(|d| d.opened(until));

        tries += 1;
        let refused = |r: &Option<_>| matches!(r, Some(Err(NotOpened::NameTaken(_))));
        let again = (refused(&main_is) || refused(&backup_is))
            && tries < NAMES_TO_TRY
            && Instant::now() < until_main;
        let still_in = |d: Result<OpeningDrive, String>, is: Option<Result<(), NotOpened>>| {
            let d = d?;
            match is {
                Some(Err(NotOpened::NameTaken(_))) if again => Ok(d),
                Some(Err(NotOpened::NameTaken(e) | NotOpened::Failed(e))) => Err(e),
                _ => Ok(d),
            }
        };
        main = still_in(main, main_is);
        backup = backup.map(|d| still_in(d, backup_is));
        if !again {
            let main = main.map(|d| d.keep(&name));
            let backup = backup.map(|d| d.map(|d| d.keep(&name)));
            return (name, main, backup);
        }
        taken.insert(name.to_uppercase());
    }
}

/// Windows would record into a folder with a longer path, but not keep the take list there or
/// say how much room is left.
const LONGEST_FOLDER: usize = 230;

pub(crate) fn fits_windows(folder: &str) -> Result<(), String> {
    let n = folder.encode_utf16().count();
    if cfg!(windows) && n > LONGEST_FOLDER {
        return Err(format!(
            "This folder's path has {n} characters and Windows needs {LONGEST_FOLDER} or fewer. Choose one closer to the top of the drive"
        ));
    }
    Ok(())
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

/// Portable bundles (with `portable.flag` beside the app) record next to the app; installed
/// builds record to the user's Documents — never into the install folder (e.g. `/usr/bin`).
fn default_primary_dir() -> PathBuf {
    // Unit tests must never read or write the developer's real recordings folder.
    // Each engine gets its own, so tests running side by side do not share a session.
    if cfg!(test) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        return std::env::temp_dir().join(format!("rr-test-default-{}-{n}", std::process::id()));
    }
    if let Some(parent) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .filter(|dir| dir.join(rr_storage::PORTABLE_FLAG_FILENAME).is_file())
    {
        let candidate = parent.join("ResonateRecordings");
        if std::fs::create_dir_all(&candidate).is_ok() {
            return candidate;
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let docs = PathBuf::from(home)
            .join("Documents")
            .join("ResonateRecordings");
        if std::fs::create_dir_all(&docs).is_ok() {
            return docs;
        }
    }
    std::env::temp_dir().join("ResonateRecordings")
}

/// Two names for one folder, for example through a link or a mapped drive.
pub(crate) fn same_folder(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

#[cfg(test)]
#[path = "recorder_bridge_tests.rs"]
mod tests;
