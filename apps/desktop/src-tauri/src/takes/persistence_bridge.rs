//! Drive-resident SQLite (`take_log.sqlite`) + `project.json` persistence (`rr-storage`)
//! (post-take Whisper lives in `transcribe_queue`).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use rr_storage::{ProjectManifest, ProjectTakeDb, TakeRecord};

use crate::cart::types::{FullStateDto, TakeDto};
use crate::system::stay_alive::{caught, start};

type Job = Box<dyn FnOnce() + Send>;

/// Why the last attempt to save the take log failed. `None` = it is safely on the drive.
static SAVE_ERROR: Mutex<Option<String>> = Mutex::new(None);

/// Do disk housekeeping one job after another on a thread of its own, so that a drive that
/// hangs never holds up the recorder or the screen.
pub fn save_later(job: impl FnOnce() + Send + 'static) {
    static SAVER: OnceLock<Saver> = OnceLock::new();
    if cfg!(test) {
        return job();
    }
    SAVER.get_or_init(|| Saver::start(a_job_failed)).give(job);
}

/// The next save that works clears this, as it does with a drive that did not answer. The banner
/// about something that failed inside stays.
fn a_job_failed() {
    let mut e = SAVE_ERROR.lock().unwrap_or_else(PoisonError::into_inner);
    *e = Some("something failed inside the app while it was saving".to_owned());
}

struct Saver {
    jobs: Mutex<Sender<Job>>,
    failed: fn(),
}

impl Saver {
    /// `failed` is told of each job that failed badly. The others are done all the same.
    fn start(failed: fn()) -> Self {
        let (tx, jobs) = mpsc::channel::<Job>();
        start("saver", move || {
            for job in jobs {
                if caught(job).is_none() {
                    failed();
                }
            }
        });
        let jobs = Mutex::new(tx);
        Self { jobs, failed }
    }

    fn give(&self, job: impl FnOnce() + Send + 'static) {
        let jobs = self.jobs.lock().unwrap_or_else(PoisonError::into_inner);
        let sent = jobs.send(Box::new(job));
        drop(jobs);
        // The computer had no thread left to save with. Late is better than never.
        if let Err(back) = sent {
            if caught(back.0).is_none() {
                (self.failed)();
            }
        }
    }
}

/// Wait until everything handed to [`save_later`] so far is done.
pub fn finish_saving(patience: Duration) -> bool {
    let (tx, done) = mpsc::channel();
    save_later(move || {
        let _ = tx.send(());
    });
    done.recv_timeout(patience).is_ok()
}

pub fn save_error() -> Option<String> {
    if cfg!(test) {
        return None; // Shared by all tests of the process.
    }
    let e = SAVE_ERROR.lock().unwrap_or_else(PoisonError::into_inner);
    e.clone()
}

fn saved<T, E: std::fmt::Display>(dir: &Path, result: Result<T, E>) {
    if let Ok(mut e) = SAVE_ERROR.lock() {
        *e = result
            .err()
            .map(|e| format!("could not write to {}: {e}", dir.display()));
    }
}

const TAKE_LIST: &str = "take_log.sqlite";

/// Load persisted `project.json` and SQLite takes from `primary_dir` if present.
/// `Err`: the takes in there could not be read, and what to tell the operator.
pub fn load_session_from_disk(state: &mut FullStateDto, primary_dir: &Path) -> Result<(), String> {
    finish_saving(Duration::from_secs(5));
    if let Ok(manifest) = ProjectManifest::load(primary_dir) {
        if !manifest.project_name.trim().is_empty() {
            state.project = manifest.project_name;
        }
        if !manifest.current_roll.trim().is_empty() {
            state.roll = manifest.current_roll;
        }
        if !manifest.current_scene.trim().is_empty() {
            state.scene = manifest.current_scene;
        }
        state.take = manifest.next_take.max(1);
        state.sample_rate = manifest.sample_rate;
        state.bit_depth = manifest.bit_depth;
        state.fps = manifest.frame_rate;
        for (i, name) in manifest.track_names.iter().enumerate() {
            if let Some(tr) = state.tracks.get_mut(i) {
                if !name.trim().is_empty() {
                    tr.name = name.clone();
                }
            }
        }
    }

    if !primary_dir.join(TAKE_LIST).is_file() {
        return Ok(());
    }
    let read = ProjectTakeDb::open(primary_dir).and_then(|db| db.search_takes("", None));
    let records = read.map_err(|e| {
        if e.is_damaged_list() {
            put_list_aside(primary_dir)
        } else {
            format!("The take list in {} cannot be read ({e}). The recordings are not affected. Restart to try again", primary_dir.display())
        }
    })?;
    if !records.is_empty() {
        // The log is in recording order; the app keeps the newest take first.
        state.takes = records
            .into_iter()
            .rev()
            .map(|r| take_record_to_dto(r, primary_dir))
            .collect();
    }
    Ok(())
}

/// Nothing can be written into a damaged list either. The next take starts a new one.
fn put_list_aside(dir: &Path) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let aside = format!("take_log-damaged-{}.sqlite", now.map_or(0, |d| d.as_secs()));
    // Its two helpers first: a new list would take them for its own.
    for end in ["-wal", "-shm", ""] {
        let from = dir.join(format!("{TAKE_LIST}{end}"));
        if !from.exists() {
            continue;
        }
        if let Err(e) = std::fs::rename(&from, dir.join(format!("{aside}{end}"))) {
            return format!("The take list {} is damaged and cannot be put aside ({e}). New takes are recorded, but not listed after a restart", from.display());
        }
    }
    format!("The take list in {} was damaged. It is kept as {aside} and a new one is started. The recordings are all still there", dir.display())
}

/// Persist `project.json` atomically to `primary_dir`.
pub fn save_manifest_to_disk(state: &FullStateDto, primary_dir: &Path) {
    let manifest = manifest_of(state);
    let dir = primary_dir.to_path_buf();
    save_later(move || saved(&dir, manifest.save_atomic(&dir)));
}

impl crate::cart::engine_bridge::DesktopEngine {
    /// Name of the show: goes into every file, every report and the title bar.
    pub fn set_project(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("The project needs a name".into());
        }
        if self.is_recording() {
            return Err("STOP first: the name is already in the file that is rolling".into());
        }
        self.state.project = name.to_owned();
        let dir = std::path::PathBuf::from(self.recorder_primary_dir());
        save_manifest_to_disk(&self.state, &dir);
        self.bump_state_rev();
        Ok(())
    }
}

fn manifest_of(state: &FullStateDto) -> ProjectManifest {
    ProjectManifest {
        project_name: state.project.clone(),
        production_company: String::new(),
        sound_mixer: String::new(),
        boom_operator: String::new(),
        current_roll: state.roll.clone(),
        current_scene: state.scene.clone(),
        next_take: state.take,
        sample_rate: state.sample_rate,
        bit_depth: state.bit_depth,
        frame_rate: state.fps.clone(),
        path_template: crate::takes::recorder_meta::DESKTOP_PATH_TEMPLATE.into(),
        track_names: state.tracks.iter().map(|t| t.name.clone()).collect(),
    }
}

/// Remove a take's row from `take_log.sqlite` (the WAV itself is archived, never deleted).
pub fn forget_take(take_id: &str, primary_dir: &Path) -> Result<(), String> {
    finish_saving(Duration::from_secs(5));
    let db = ProjectTakeDb::open(primary_dir).map_err(|e| format!("open take log: {e}"))?;
    db.delete_take(take_id)
        .map_err(|e| format!("remove take from log: {e}"))
}

/// Upsert one recorded or updated take into `take_log.sqlite` + refresh `project.json`.
pub fn persist_take_and_manifest(take: &TakeDto, state: &FullStateDto, primary_dir: &Path) {
    persist_takes(std::slice::from_ref(take), state, primary_dir);
}

pub fn persist_takes(takes: &[TakeDto], state: &FullStateDto, primary_dir: &Path) {
    let rows: Vec<TakeRecord> = takes.iter().map(|t| row(t, state, primary_dir)).collect();
    let manifest = manifest_of(state);
    let dir = primary_dir.to_path_buf();
    save_later(move || {
        let logged = ProjectTakeDb::open(&dir).and_then(|db| db.upsert_takes(&rows));
        let project = manifest.save_atomic(&dir);
        saved(&dir, logged.and(project.map(|_| ())));
    });
}

fn row(take: &TakeDto, state: &FullStateDto, primary_dir: &Path) -> TakeRecord {
    let sr = take.sample_rate.unwrap_or(state.sample_rate).max(1);
    let duration_frames = (take.duration_secs.max(0.0) * f64::from(sr)).round() as u64;
    TakeRecord {
        file_uid: take.id.clone(),
        roll: take.roll.clone(),
        scene: take.scene.clone(),
        take: format!("{:02}", take.take),
        tc_start: take.tc_start.clone(),
        tc_end: crate::timecode::tc_clock::tc_end_str(
            &take.tc_start,
            &state.fps,
            sr,
            duration_frames,
        ),
        duration_frames,
        sample_rate: sr,
        channels: take.track_count as u16,
        circled: take.circled,
        wild_track: take.wild_track,
        false_take: take.false_take,
        notes: take.notes.clone(),
        relative_path: take
            .file_path
            .as_deref()
            .map_or_else(|| take.filename.clone(), |p| inside(primary_dir, p)),
        sha256_hex: take.sha256.clone().unwrap_or_default(),
        verified_mirror: take.mirror_verified == Some(true),
        mirror_failed: take.mirror_verified == Some(false),
        track_names: take.track_names.clone(),
        edit_owed: take.edit_owed,
        moving: (take.moving.as_ref())
            .and_then(|m| serde_json::to_string(m).ok())
            .unwrap_or_default(),
        new_name: take.new_name.clone().unwrap_or_default(),
    }
}

/// The file as seen from the recording folder, so that the log stays right when the drive gets
/// another letter or goes to another computer.
fn inside(dir: &Path, file: &str) -> String {
    let Ok(rel) = Path::new(file).strip_prefix(dir) else {
        return file.to_owned();
    };
    let parts: Vec<_> = rel.iter().map(|p| p.to_string_lossy()).collect();
    parts.join("/")
}

/// Where a logged file is now. Older logs hold the full path of the day it was recorded.
fn find_file(r: &TakeRecord, dir: &Path) -> PathBuf {
    let stored: PathBuf = dir.join(&r.relative_path).components().collect();
    // Another take may have its name in the folder of the new roll.
    if stored.is_file() || r.edit_owed {
        return stored;
    }
    let name = r.relative_path.rsplit(['/', '\\']).next();
    let here = dir
        .join(rr_bwf::sanitize_component(&r.roll))
        .join(name.unwrap_or_default());
    if here.is_file() {
        here
    } else {
        stored
    }
}

fn take_record_to_dto(r: TakeRecord, primary_dir: &Path) -> TakeDto {
    let take_num = r.take.trim_start_matches('T').parse::<u32>().unwrap_or(1);
    let dur_secs = if r.sample_rate > 0 {
        r.duration_frames as f64 / f64::from(r.sample_rate)
    } else {
        0.0
    };
    let moving: Option<crate::takes::take_move::Moving> = serde_json::from_str(&r.moving).ok();
    let begun = moving.as_ref().and_then(|m| m.find(primary_dir));
    let resolved = begun.unwrap_or_else(|| find_file(&r, primary_dir));
    let filename = resolved
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| format!("{}_T{:02}.WAV", r.scene, take_num));
    TakeDto {
        id: r.file_uid,
        scene: r.scene,
        take: take_num,
        roll: r.roll,
        tc_start: r.tc_start,
        duration_secs: dur_secs,
        duration_tc: crate::timecode::tc_clock::format_duration_hms(dur_secs),
        track_count: usize::from(r.channels),
        circled: r.circled,
        wild_track: r.wild_track,
        false_take: r.false_take,
        notes: r.notes,
        filename,
        file_path: Some(resolved.to_string_lossy().into_owned()),
        verified: resolved.is_file(),
        track_names: r.track_names,
        sample_rate: (r.sample_rate > 0).then_some(r.sample_rate),
        sha256: (!r.sha256_hex.is_empty()).then_some(r.sha256_hex),
        mirror_verified: match (r.verified_mirror, r.mirror_failed) {
            (_, true) => Some(false),
            (true, _) => Some(true),
            _ => None,
        },
        backup_path: None,
        edit_owed: r.edit_owed,
        moving,
        new_name: (!r.new_name.is_empty()).then_some(r.new_name),
    }
}

#[cfg(test)]
#[path = "saver_tests.rs"]
mod saver_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cart::engine_bridge::DesktopEngine;
    use std::fs;

    #[test]
    fn takes_are_found_after_the_drive_got_another_letter() {
        let base = std::env::temp_dir().join(format!("rr-moved-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (old, new) = (base.join("E"), base.join("F"));
        fs::create_dir_all(old.join("S001")).expect("mkdir");
        let state = DesktopEngine::new().state.clone();
        let mut take = crate::cart::seed::test_take();
        let file = old.join("S001").join("12A_T03.WAV");
        fs::write(&file, b"RIFF").expect("write");
        take.file_path = Some(file.display().to_string());
        persist_take_and_manifest(&take, &state, &old);
        // Logged by an older version: the full path on another computer.
        fs::write(old.join("S001").join("OLD.WAV"), b"RIFF").expect("write");
        take.id = "older-version".into();
        take.file_path = Some("E:\\Rec\\S001\\OLD.WAV".into());
        persist_take_and_manifest(&take, &state, &old);
        fs::rename(&old, &new).expect("another letter");

        let mut state = state;
        load_session_from_disk(&mut state, &new).expect("list");
        assert_eq!(state.takes.len(), 2);
        for t in &state.takes {
            assert!(t.verified, "{} is reported as missing", t.id);
            assert!(t
                .file_path
                .as_deref()
                .is_some_and(|p| Path::new(p).starts_with(&new)));
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_missing_backup_is_still_missing_after_a_restart() {
        let dir = std::env::temp_dir().join(format!("rr-nobackup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let state = DesktopEngine::new().state.clone();
        for (id, mark) in [("bad", Some(false)), ("good", Some(true)), ("single", None)] {
            let mut take = crate::cart::seed::test_take();
            take.id = id.into();
            take.mirror_verified = mark;
            persist_take_and_manifest(&take, &state, &dir);
            let mut again = DesktopEngine::new().state.clone();
            load_session_from_disk(&mut again, &dir).expect("list");
            assert_eq!(again.takes[0].mirror_verified, mark, "{id}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sqlite_and_project_manifest_round_trip() {
        let dir = std::env::temp_dir().join(format!("rr-persist-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");

        let mut engine = DesktopEngine::new();
        engine.state.project = "PERSIST_TEST".into();
        engine.state.scene = "44B".into();
        engine.state.take = 9;
        engine.state.takes.insert(0, crate::cart::seed::test_take());
        let sample_take = engine.state.takes[0].clone();
        persist_take_and_manifest(&sample_take, &engine.state, &dir);
        let mut newer = sample_take.clone();
        newer.id = "newer-take".into();
        newer.take += 1;
        persist_take_and_manifest(&newer, &engine.state, &dir);
        // Updating an older take (circling it) must not move it to the top.
        let mut circled = sample_take.clone();
        circled.circled = true;
        persist_take_and_manifest(&circled, &engine.state, &dir);

        let mut reloaded = DesktopEngine::new();
        load_session_from_disk(&mut reloaded.state, &dir).expect("list");
        assert_eq!(reloaded.state.project, "PERSIST_TEST");
        assert_eq!(reloaded.state.scene, "44B");
        assert_eq!(reloaded.state.take, 9);
        assert_eq!(reloaded.state.takes.len(), 2);
        assert_eq!(
            reloaded.state.takes[0].id, "newer-take",
            "newest take first after a restart"
        );
        assert_eq!(reloaded.state.takes[1].id, sample_take.id);
        assert!(reloaded.state.takes[1].circled);

        let _ = fs::remove_dir_all(&dir);
    }
}
