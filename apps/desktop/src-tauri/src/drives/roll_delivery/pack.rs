//! WRAP PACK: one roll with its reports and checksum lists in one folder on any drive, every
//! file read back from there. Unlike the work on the recording drives it does not start again
//! after a take: it waits and goes on.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rr_storage::{copy_checked, query_disk_space, split_poly_to_mono, MhlEntry, RollManifest};
use tauri::State;

use super::copies::Failed;
use super::lists::{files_of, list_path};
use super::{close_roll, no_take_rolls, say, Known};
use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::DesktopEngine;
use crate::system::stay_alive::lock;

const WAIT: Duration = Duration::from_millis(200);
const MONO: &str = "MonoISOs";
static CANCELLED: AtomicBool = AtomicBool::new(false);

/// Waits while a take rolls. False = cancelled.
pub(super) fn go_on(shared: &Arc<Mutex<DesktopEngine>>) -> impl FnMut() -> bool + '_ {
    let mut free = no_take_rolls(shared);
    move || {
        while !CANCELLED.load(Ordering::Relaxed) {
            if free() {
                return true;
            }
            std::thread::sleep(WAIT);
        }
        false
    }
}

/// A new job: what was cancelled was the one before.
pub(super) fn not_cancelled() {
    CANCELLED.store(false, Ordering::Relaxed);
}

pub(super) fn said(e: impl Into<Failed>) -> String {
    match e.into() {
        Failed::Stopped => "cancelled".into(),
        Failed::Because(why) => why,
    }
}

/// `DELIVERY_S001`, or the next free name: a pack that was handed over is never touched again.
pub(super) fn free_name(parent: &Path, what: &str, roll: &str) -> PathBuf {
    let name = format!("{what}_{}", rr_bwf::sanitize_component(roll));
    let first = parent.join(&name);
    let more = (2..).map(|n: u32| parent.join(format!("{name}_{n}")));
    let mut all = std::iter::once(first.clone()).chain(more);
    all.find(|p| !p.exists()).unwrap_or(first)
}

pub fn wrap_pack(
    shared: &Arc<Mutex<DesktopEngine>>,
    roll: &str,
    parent: &Path,
    mono: bool,
) -> Result<String, String> {
    if !parent.is_dir() {
        return Err(format!("{} is not there", parent.display()));
    }
    not_cancelled();
    let known = lock(shared).copies.owed.known.clone();
    let mut known: MutexGuard<'_, Known> = super::whole(&known);
    let problems = loop {
        if !go_on(shared)() {
            return Err("cancelled".into());
        }
        if let Some(problems) = close_roll(shared, &mut known, roll, true) {
            break problems;
        }
    };
    if !problems.is_empty() {
        return Err(problems.join(". "));
    }
    let there = lock(shared).folders_there();
    let list = there.iter().map(|f| list_path(f, roll));
    let list = list.into_iter().find(|p| p.is_file());
    let from = list.as_deref().and_then(Path::parent);
    let from = from.ok_or_else(|| format!("roll {roll} has no files"))?;

    let to = free_name(parent, "DELIVERY", roll);
    let mut building = to.clone().into_os_string();
    building.push(".incomplete");
    let building = PathBuf::from(building);
    // Left by a pack that was broken off. Only ever a second copy.
    let _ = fs::remove_dir_all(&building);
    let built = build(shared, &mut known, roll, from, parent, &building, mono);
    let done = built.and_then(|done| {
        fs::rename(&building, &to).map_err(|e| e.to_string())?;
        Ok(done)
    });
    if done.is_err() {
        let _ = fs::remove_dir_all(&building);
    }
    let (files, bytes) = done?;
    Ok(format!(
        "{}: {files} files, {}, every one read back",
        to.display(),
        size_text(bytes)
    ))
}

pub(super) fn size_text(bytes: u64) -> String {
    let mb = bytes.div_ceil(1_000_000);
    if mb < 1_000 {
        format!("{mb} MB")
    } else {
        format!("{:.1} GB", bytes as f64 / 1e9)
    }
}

fn build(
    shared: &Arc<Mutex<DesktopEngine>>,
    known: &mut Known,
    roll: &str,
    from: &Path,
    parent: &Path,
    to: &Path,
    mono: bool,
) -> Result<(usize, u64), String> {
    let text = |e: std::io::Error| e.to_string();
    let mut go = go_on(shared);
    let files = files_of(from).map_err(text)?;
    let size = |p: &PathBuf| p.metadata().map_or(0, |m| m.len());
    let need = files.iter().map(size).sum::<u64>() * if mono { 2 } else { 1 };
    if query_disk_space(parent).is_ok_and(|(free, _)| free < need) {
        let need = size_text(need);
        return Err(format!("not enough room there, {need} are needed"));
    }
    fs::create_dir(to).map_err(text)?;
    let mut list = RollManifest::begin(roll);
    let mut bytes = 0;
    for (n, path) in (1..).zip(&files) {
        let name = path.file_name().unwrap_or_default();
        let what = name.to_string_lossy();
        let of = files.len();
        say(shared, Some(format!("Wrap pack: file {n} of {of}, {what}")));
        let want = known.read(path, &mut go).map_err(said)?.sha256_hex;
        let copy = to.join(name);
        let done = copy_checked(path, &copy, to, Some(&want), &mut go).map_err(said)?;
        bytes += done.checksums().file_size_bytes;
        list.upsert(MhlEntry::of_file(what, &copy, done.checksums()));
        let is_wav = path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("wav"));
        if !(mono && is_wav) {
            continue;
        }
        for part in split_poly_to_mono(&copy, &to.join(MONO)).map_err(|e| e.to_string())? {
            let sums = known.read(&part, &mut go).map_err(said)?;
            let name = part.strip_prefix(to).unwrap_or(&part).to_string_lossy();
            bytes += sums.file_size_bytes;
            list.upsert(MhlEntry::of_file(name.replace('\\', "/"), &part, &sums));
        }
    }
    list.write_to_dir(to).map_err(|e| e.to_string())?;
    Ok((list.entries.len(), bytes))
}

#[tauri::command]
pub async fn make_wrap_pack(
    engine: State<'_, SharedEngine>,
    roll: String,
    folder: String,
    mono: bool,
) -> Result<String, String> {
    let shared = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || {
        let done = wrap_pack(&shared, &roll, Path::new(&folder), mono);
        say(&shared, None);
        done
    })
    .await
    .map_err(|e| format!("wrap pack failed: {e}"))?
}

#[tauri::command]
pub fn cancel_wrap_pack() {
    CANCELLED.store(true, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_small_pack_is_not_called_nothing() {
        let text = super::size_text;
        assert_eq!(text(4_200_000), "5 MB");
        assert_eq!(text(999_000_000), "999 MB");
        assert_eq!(text(23_450_000_000), "23.4 GB");
    }
}
