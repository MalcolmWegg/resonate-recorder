//! Post-take read-back verification: SHA-256 of the primary file and, when a mirror drive is
//! configured, byte-for-byte comparison with the backup copy. Runs off the UI/audio threads;
//! results are written to the take list, `take_log.sqlite` and the sound report.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rr_storage::hash_file_readback;

use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::TakeDto;
use crate::system::stay_alive::{lock, start};
use crate::takes::take_move::to_its_place;
use crate::takes::take_ops_bridge::{same_words, tags_are_behind, write_take_files};

pub const BANNER_MIRROR: &str = "MIRROR_VERIFY";
/// How long to wait for a drive that had not finished when the take was stopped.
const LATE_PATIENCE: Duration = Duration::from_secs(600);
/// One take at a time: two jobs must never write into the same file.
static FILE_WORK: Mutex<()> = Mutex::new(());

/// Wait for the turn to work on the files of a take. Never while holding the engine.
pub fn file_turn() -> std::sync::MutexGuard<'static, ()> {
    FILE_WORK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Result of verifying one take on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakeVerification {
    pub sha256: Option<String>,
    /// `None` = no mirror to compare against.
    pub mirror_ok: Option<bool>,
    pub error: Option<String>,
}

pub fn verify_take_files(primary: &Path, backup: Option<&Path>) -> TakeVerification {
    let p = match hash_file_readback(primary) {
        Ok(h) => h,
        Err(e) => {
            // The list shows NO BACKUP, so say it when the only good copy is that one.
            let whole = backup.filter(|b| hash_file_readback(b).is_ok());
            let rest = whole.map(|b| format!(". The backup copy can be read: {}", b.display()));
            return TakeVerification {
                sha256: None,
                mirror_ok: backup.map(|_| false),
                error: Some(format!(
                    "read-back of {} failed: {e}{}",
                    primary.display(),
                    rest.unwrap_or_default()
                )),
            };
        }
    };
    let (mirror_ok, error) = match backup {
        None => (None, None),
        Some(b) => match hash_file_readback(b) {
            Ok(h) if h.sha256_hex == p.sha256_hex => (Some(true), None),
            Ok(_) => (
                Some(false),
                Some(format!("backup {} differs from primary", b.display())),
            ),
            Err(e) => (
                Some(false),
                Some(format!("read-back of backup {} failed: {e}", b.display())),
            ),
        },
    };
    TakeVerification {
        sha256: Some(p.sha256_hex),
        mirror_ok,
        error,
    }
}

/// After STOP: bring the tags in the files up to date (notes and names from during the take),
/// hash them in the background and publish the result.
///
/// Never touches the engine lock on the calling thread, so it is safe to call while the
/// caller still holds that lock (e.g. from inside `stop_record`).
pub fn spawn_take_verification(shared: Arc<Mutex<DesktopEngine>>, take_id: String) {
    start("take-check", move || {
        let mut failed = file_work(&shared, &take_id, false);
        // After a drive error the take can be in several files. All of them are read back.
        let others: Vec<String> = shared.lock().map_or(Vec::new(), |g| {
            let parts = g.all_parts(&take_id);
            let due = |t: &&TakeDto| t.sha256.is_none() || t.edit_owed;
            let takes = g.state.takes.iter().filter(due).map(|t| t.id.clone());
            takes
                .filter(|id| *id != take_id && parts.contains(id))
                .collect()
        });
        if others.is_empty() {
            return;
        }
        for id in &others {
            failed = failed.or(file_work(&shared, id, false));
        }
        // A part that is fine does not take back what was said about another one.
        if let (Some(why), Ok(mut g)) = (failed, shared.lock()) {
            g.push_banner("CRITICAL", BANNER_MIRROR, &format!("VERIFY FAILED: {why}"));
            g.bump_state_rev();
        }
    });
}

/// After an edit in the take list: the same, but not while a take is rolling. The drives have
/// only the recording to do then, and the edit is already safe in the take log.
pub fn spawn_retag(shared: Arc<Mutex<DesktopEngine>>, take_id: String) {
    spawn_retags(shared, vec![take_id]);
}

/// One after the other. What went wrong with one of them still shows after the others.
pub fn spawn_retags(shared: Arc<Mutex<DesktopEngine>>, take_ids: Vec<String>) {
    start("take-tags", move || {
        // First the take log, then the files: after a power cut the log knows what is owed.
        crate::takes::persistence_bridge::finish_saving(LATE_PATIENCE);
        let work = |id: &String| file_work(&shared, id, true);
        let failed: Vec<String> = take_ids.iter().filter_map(work).collect();
        if let Some(why) = failed.first() {
            let mut g = lock(&shared);
            let text = match failed.len() {
                1 => format!("VERIFY FAILED: {why}"),
                n => format!("VERIFY FAILED for {n} takes. The first: {why}"),
            };
            g.push_banner("CRITICAL", BANNER_MIRROR, &text);
            g.bump_state_rev();
        }
    });
}

/// Edits whose files were not written yet: the app was closed, or a drive was away.
pub fn finish_edits(shared: Arc<Mutex<DesktopEngine>>) {
    let owed: Vec<String> = {
        let g = lock(&shared);
        let owed = g.state.takes.iter().filter(|t| t.edit_owed);
        owed.map(|t| t.id.clone()).collect()
    };
    if !owed.is_empty() {
        spawn_retags(shared, owed);
    }
}

/// The recording folders, as they lie on the drives.
fn roots(g: &DesktopEngine) -> Vec<PathBuf> {
    let folders = g.recorder.storage_paths();
    let all = [Some(folders.primary_dir), folders.backup_dir];
    all.into_iter().flatten().map(PathBuf::from).collect()
}

/// Returns what went wrong.
fn file_work(shared: &Arc<Mutex<DesktopEngine>>, take_id: &str, edited: bool) -> Option<String> {
    while edited && lock(shared).is_recording() {
        std::thread::sleep(Duration::from_millis(250));
    }
    let paths = Some(lock(shared)).and_then(|g| {
        let t = g.state.takes.iter().find(|t| t.id == take_id)?;
        let (p, b) = (t.file_path.clone()?, t.backup_path.clone());
        let main = g.recorder.still_writing(&[&p]).pop();
        let copy = b
            .as_ref()
            .and_then(|b| g.recorder.still_writing(&[b]).pop());
        Some((p, b, main, copy))
    });
    let (mut primary, mut backup, main, copy) = paths?;
    // A slow drive may still be busy with the end of the take.
    let late: Vec<_> = main.iter().chain(&copy).collect();
    for drive in &late {
        drive.wait_closed(LATE_PATIENCE);
    }
    if let (Some(drive), Ok(mut g)) = (&main, shared.lock()) {
        g.list_late_parts(take_id, drive);
    }
    let failed = late.iter().find_map(|d| match d.error() {
        None if !d.is_closed() => Some("the drive never answered".to_owned()),
        e => e,
    });
    let turn = file_turn();
    let (mut take, folders) = Some(lock(shared)).and_then(|g| {
        let t = g.state.takes.iter().find(|t| t.id == take_id)?;
        Some((t.clone(), roots(&g)))
    })?;
    // Never into a file whose drive has not let go of it, and never while the next take
    // rolls: a note that needs more room than the header has means copying the whole file.
    let rolling = lock(shared).is_recording();
    if rolling && edited {
        // It began while this waited for its turn.
        drop(turn);
        return file_work(shared, take_id, edited);
    }
    let quiet = !rolling && late.iter().all(|d| d.is_closed());
    let tagged = match quiet {
        true => write_take_files(&take),
        false => Ok(false),
    };
    let moved = match quiet && tagged.is_ok() {
        true => to_its_place(shared, &mut take, &folders),
        false => Ok(false),
    };
    let mut tagged = tagged;
    if moved == Ok(true) {
        primary = take.file_path.clone()?;
        backup.clone_from(&take.backup_path);
        // Their name is also inside.
        tagged = write_take_files(&take);
    }
    let copy_there = backup.as_deref().is_none_or(|b| Path::new(b).is_file());
    let all_written = quiet && copy_there && tagged.is_ok() && moved.is_ok();
    let owed = rolling && (take.edit_owed || tags_are_behind(&take));
    if edited && tagged == Ok(false) && moved == Ok(false) && take.sha256.is_some() {
        // An earlier job has done it.
        if all_written && take.edit_owed {
            edit_is_written(shared, &take);
        }
        return None;
    }
    let mut res = verify_take_files(Path::new(&primary), backup.as_deref().map(Path::new));
    if let Some(e) = failed {
        res.error = Some(format!("the end of the take is missing on one drive ({e})"));
    } else if let Err(e) = tagged {
        res.error = Some(format!("notes and flags are not in the file ({e})"));
    } else if let Err(e) = moved {
        let place = format!(
            "the folder and name of roll {} scene {}",
            take.roll, take.scene
        );
        res.error = Some(format!("the files do not have {place} ({e})"));
    }
    let main_done = main.is_some_and(|d| d.is_closed() && d.error().is_none());
    let mut g = lock(shared);
    let pdir = PathBuf::from(g.recorder_primary_dir());
    // After a change of folder another take may have this ID.
    let same =
        |t: &&mut TakeDto| t.id == take_id && t.file_path.as_deref() == Some(primary.as_str());
    if let Some(t) = g.state.takes.iter_mut().find(same) {
        t.sha256 = res.sha256.clone();
        t.verified |= main_done;
        t.edit_owed &= !(all_written && same_words(t, &take));
        if res.mirror_ok.is_some() {
            t.mirror_verified = res.mirror_ok;
        }
        let snapshot = t.clone();
        let state = g.state.clone();
        crate::takes::persistence_bridge::persist_take_and_manifest(&snapshot, &state, &pdir);
        g.roll_changed(&snapshot.roll);
    }
    match &res.error {
        Some(e) => g.push_banner("CRITICAL", BANNER_MIRROR, &format!("VERIFY FAILED: {e}")),
        None => g.clear_banner(BANNER_MIRROR),
    }
    g.bump_state_rev();
    drop(g);
    if owed {
        spawn_retag(Arc::clone(shared), take_id.to_owned());
    }
    res.error
}

fn edit_is_written(shared: &Arc<Mutex<DesktopEngine>>, take: &TakeDto) {
    let mut g = lock(shared);
    let same = |t: &&mut TakeDto| t.id == take.id && same_words(t, take);
    if let Some(t) = g.state.takes.iter_mut().find(same) {
        t.edit_owed = false;
        let (snapshot, dir) = (t.clone(), PathBuf::from(g.recorder_primary_dir()));
        crate::takes::persistence_bridge::persist_take_and_manifest(&snapshot, &g.state, &dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_is_only_verified_when_a_matching_backup_exists() {
        let dir = std::env::temp_dir().join(format!("rr-verify-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let (a, b, c) = (dir.join("a.wav"), dir.join("b.wav"), dir.join("c.wav"));
        std::fs::write(&a, b"RIFF-same").expect("w");
        std::fs::write(&b, b"RIFF-same").expect("w");
        std::fs::write(&c, b"RIFF-diff").expect("w");

        let solo = verify_take_files(&a, None);
        assert_eq!(
            solo.mirror_ok, None,
            "no backup must never read as verified"
        );
        assert_eq!(solo.sha256.as_deref().map(str::len), Some(64));
        assert_eq!(verify_take_files(&a, Some(&b)).mirror_ok, Some(true));
        let bad = verify_take_files(&a, Some(&c));
        assert_eq!(bad.mirror_ok, Some(false));
        assert!(bad.error.is_some());
        let gone = verify_take_files(&dir.join("gone.wav"), Some(&b));
        assert_eq!((gone.sha256, gone.mirror_ok), (None, Some(false)));
        let text = gone.error.unwrap_or_default();
        assert!(
            text.contains("backup copy can be read") && text.contains("b.wav"),
            "{text}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression: `stop_record` calls this while holding the engine lock (it deadlocked the UI).
    #[test]
    fn spawning_while_holding_the_engine_lock_does_not_deadlock() {
        let shared = Arc::new(Mutex::new(DesktopEngine::new()));
        let (tx, rx) = std::sync::mpsc::channel();
        let s2 = Arc::clone(&shared);
        std::thread::spawn(move || {
            let _held = s2.lock().expect("lock");
            spawn_take_verification(Arc::clone(&s2), "no-such-take".into());
            let _ = tx.send(());
        });
        assert!(
            rx.recv_timeout(std::time::Duration::from_secs(5)).is_ok(),
            "spawn_take_verification blocked on the caller's engine lock"
        );
    }
}
