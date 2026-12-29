//! The files of a take lie in the folder of its roll and are called after its scene and take.
//! When the operator changes these the files follow, on both drives, or stay as they are on both.
//!
//! The take log says first from where to where they go. When the power fails in between, the
//! next start finds each copy at one of the two places and finishes the move.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rr_bwf::sanitize_component;
use serde::{Deserialize, Serialize};

use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::TakeDto;
use crate::script::transcribe_queue::sidecar_path;
use crate::system::stay_alive::lock;
use crate::takes::persistence_bridge::{finish_saving, persist_take_and_manifest, save_error};

/// How long the drive may take to write the log before a file is touched.
const LOG_PATIENCE: Duration = Duration::from_secs(20);

/// A move that has begun. Both are relative to the recording folder: `D002/14_T01.WAV`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moving {
    pub from: String,
    pub to: String,
}

impl Moving {
    /// Where the copy in this recording folder is now.
    pub fn find(&self, root: &Path) -> Option<PathBuf> {
        let both = [under(root, &self.to), under(root, &self.from)];
        both.into_iter().find(|p| p.is_file())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Plan {
    moving: Moving,
    main: (PathBuf, PathBuf),
    backup: Option<(PathBuf, PathBuf)>,
}

/// Part by part: on Windows `join("D002/14.WAV")` keeps the slash, and the path is then another
/// text than the one the drive gives for the same file.
fn under(root: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(root.to_path_buf(), |at, part| at.join(part))
}

/// The recording folder a file lies in. `None` = in none of them, and none of our business.
fn root_of<'a>(file: &Path, roots: &'a [PathBuf]) -> Option<&'a PathBuf> {
    let folder = file.parent()?.parent()?;
    roots.iter().find(|r| *r == folder)
}

/// Windows and Mac find `14a_T01.WAV` also as `14A_T01.WAV`.
fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// True if the file has the name `stem`, perhaps with a number behind it.
fn is_called(file: &Path, stem: &str) -> bool {
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    name.strip_prefix(stem).is_some_and(|behind| {
        let number = behind.strip_prefix('_').unwrap_or("-");
        behind.is_empty() || number.bytes().all(|b| b.is_ascii_digit())
    })
}

/// A name nobody has in any of the folders: both copies get the same one. `files` are the two.
fn free_name(stem: &str, files: &[&Path], folders: &[PathBuf]) -> Option<String> {
    let ext = files.first()?.extension().unwrap_or_default();
    let ext = ext.to_string_lossy();
    let another = |p: &Path| p.exists() && !files.iter().any(|f| same_file(f, p));
    let taken = |name: &str| {
        let mut all = folders.iter().map(|f| f.join(name));
        all.any(|p| another(&p) || (!p.exists() && sidecar_path(&p).exists()))
    };
    let more = (1..10_000).map(|n| format!("{stem}_{n:02}.{ext}"));
    std::iter::once(format!("{stem}.{ext}"))
        .chain(more)
        .find(|n| !taken(n))
}

/// `Ok(None)` = every file is where it belongs.
fn plan(take: &TakeDto, roots: &[PathBuf]) -> Result<Option<Plan>, String> {
    let Some(main) = take.file_path.as_deref().map(Path::new) else {
        return Ok(None);
    };
    let Some(root) = root_of(main, roots).filter(|_| main.is_file()) else {
        return Ok(None);
    };
    let begun = take.moving.as_ref().filter(|m| under(root, &m.to) == main);
    let folder = sanitize_component(&take.roll);
    let in_place = main.parent() == Some(root.join(&folder).as_path())
        && (take.new_name.as_deref()).is_none_or(|stem| is_called(main, stem));
    if begun.is_none() && in_place {
        return Ok(None);
    }
    let backup = take.backup_path.as_deref().map(Path::new);
    if backup.is_none() && take.mirror_verified == Some(true) {
        return Err("the backup drive with the other copy is not there now".into());
    }
    if let Some(b) = backup.filter(|b| !b.is_file()) {
        let why = "is not there now, so the copies stay where they are";
        return Err(format!("{} {why}", b.display()));
    }
    let other = backup.and_then(|b| Some((b, root_of(b, roots)?)));
    let moving = match begun {
        Some(m) => m.clone(),
        None => {
            let folders: Vec<PathBuf> = (std::iter::once(root).chain(other.map(|o| o.1)))
                .map(|r| r.join(&folder))
                .collect();
            let files: Vec<&Path> = std::iter::once(main).chain(backup).collect();
            let own = main.file_stem().unwrap_or_default().to_string_lossy();
            let stem = take.new_name.as_deref().unwrap_or(&own);
            let name = free_name(stem, &files, &folders).ok_or("no free name in the folder")?;
            let from = main.strip_prefix(root).unwrap_or(main);
            let from: Vec<_> = from.iter().map(|c| c.to_string_lossy()).collect();
            Moving {
                from: from.join("/"),
                to: format!("{folder}/{name}"),
            }
        }
    };
    let main = (main.to_path_buf(), under(root, &moving.to));
    let backup = other.map(|(b, r)| (b.to_path_buf(), under(r, &moving.to)));
    let there = |(from, to): &(PathBuf, PathBuf)| from == to;
    if there(&main) && backup.as_ref().is_none_or(there) {
        return match in_place {
            true => Ok(None),
            // It was edited again in the meantime.
            false => plan(&without_move(take), roots),
        };
    }
    Ok(Some(Plan {
        moving,
        main,
        backup,
    }))
}

fn without_move(take: &TakeDto) -> TakeDto {
    TakeDto {
        moving: None,
        ..take.clone()
    }
}

fn go((from, to): &(PathBuf, PathBuf)) -> Result<(), String> {
    if from == to {
        return Ok(());
    }
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    if to.exists() && !same_file(from, to) {
        return Err(format!("{} is there already", to.display()));
    }
    fs::rename(from, to).map_err(|e| format!("{}: {e}", from.display()))
}

/// After an error both files are where they were.
fn carry_out(plan: &Plan) -> Result<(), String> {
    go(&plan.main)?;
    if let Some(Err(e)) = plan.backup.as_ref().map(go) {
        let (from, to) = plan.main.clone();
        return Err(match go(&(to, from)) {
            Ok(()) => e,
            Err(back) => format!("{e}. And {back}"),
        });
    }
    let words = sidecar_path(&plan.main.0);
    if words.is_file() && plan.main.0 != plan.main.1 {
        // Without it the take is only transcribed again.
        let _ = fs::rename(&words, sidecar_path(&plan.main.1));
    }
    Ok(())
}

/// Change the take in the list and the log, if its files are still those of `take`.
fn note(shared: &Arc<Mutex<DesktopEngine>>, take: &TakeDto, change: impl Fn(&mut TakeDto)) {
    let mut g = lock(shared);
    let same = |t: &&mut TakeDto| t.id == take.id && t.file_path == take.file_path;
    if let Some(t) = g.state.takes.iter_mut().find(same) {
        change(t);
        let (now, dir) = (t.clone(), PathBuf::from(g.recorder_primary_dir()));
        persist_take_and_manifest(&now, &g.state, &dir);
    }
}

/// The lists and reports of the roll whose folder this file has left, and of the new one.
fn both_rolls_changed(shared: &Arc<Mutex<DesktopEngine>>, left: &Path, roll: &str) {
    let folder = left.parent().and_then(Path::file_name);
    let folder = folder.unwrap_or_default().to_string_lossy().into_owned();
    let mut g = lock(shared);
    let same = |t: &&TakeDto| sanitize_component(&t.roll) == folder;
    let old = g.state.takes.iter().find(same).map(|t| t.roll.clone());
    g.roll_changed(&old.unwrap_or(folder));
    g.roll_changed(roll);
    g.bump_state_rev();
}

/// Bring the files of the take to the folder of its roll and give them its name. `Ok(true)` =
/// they have moved, and `take` knows it.
pub fn to_its_place(
    shared: &Arc<Mutex<DesktopEngine>>,
    take: &mut TakeDto,
    roots: &[PathBuf],
) -> Result<bool, String> {
    let mut moved = false;
    while let Some(p) = plan(take, roots)? {
        note(shared, take, |t| t.moving = Some(p.moving.clone()));
        if !finish_saving(LOG_PATIENCE) || save_error().is_some() {
            return Err("the take log cannot be written now".into());
        }
        let done = carry_out(&p);
        let text = |p: &Path| p.to_string_lossy().into_owned();
        let after = |t: &mut TakeDto| {
            t.moving = None;
            if done.is_ok() {
                t.filename = text(p.main.1.file_name().unwrap_or_default().as_ref());
                t.file_path = Some(text(&p.main.1));
                t.backup_path = p.backup.as_ref().map(|b| text(&b.1));
                // Unless it was edited again in the meantime.
                t.new_name = (t.new_name.take()).filter(|stem| !is_called(&p.main.1, stem));
            }
        };
        note(shared, take, after);
        after(take);
        done?;
        let left = [Some(&p.main), p.backup.as_ref()];
        let left = left.into_iter().flatten().find(|(from, to)| from != to);
        both_rolls_changed(shared, left.map_or(&p.main.0, |l| &l.0), &take.roll);
        moved = true;
    }
    if take.moving.is_some() {
        let there = take.file_path.clone().unwrap_or_default();
        let after = |t: &mut TakeDto| {
            t.moving = None;
            t.new_name = (t.new_name.take()).filter(|stem| !is_called(Path::new(&there), stem));
        };
        note(shared, take, after);
        after(take);
    }
    Ok(moved)
}

#[cfg(test)]
#[path = "take_move_tests.rs"]
mod tests;
