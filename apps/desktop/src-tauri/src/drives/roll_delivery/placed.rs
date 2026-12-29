//! PLACE BODY PACKS: finds which files of other recorders belong to which take of a roll, by
//! timecode, and writes them out beside each other into a new folder (`rr_storage::place`).

mod look;
use look::look;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use rr_bwf::{sanitize_component, BwfMetadata};
use rr_storage::{place_by_timecode, query_disk_space, Lane, MhlEntry, RollManifest};
use serde::{Deserialize, Serialize};
use tauri::State;

use super::pack::{free_name, go_on, not_cancelled, said, size_text};
use super::{say, Known};
use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::TakeDto;
use crate::system::stay_alive::lock;

type Shared = Arc<Mutex<DesktopEngine>>;

const NAME: &str = "PLACED";

/// A file of a pack.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundFile {
    /// Below the folder that was chosen.
    pub name: String,
    pub tc: String,
    pub secs: f64,
    /// How many takes of the roll it belongs to.
    pub takes: usize,
    /// Why it cannot be used.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TakePlan {
    pub filename: String,
    pub tc: String,
    /// The packs that recorded meanwhile, and how much of the take each has, in percent.
    pub packs: Vec<(String, u8)>,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub files: Vec<FoundFile>,
    pub takes: Vec<TakePlan>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wish {
    pub roll: String,
    /// With the files of the packs.
    pub folder: String,
    /// The clocks of the packs were this much ahead of the cart's (negative: behind).
    #[serde(default)]
    pub ahead_ms: f64,
}

struct Pack {
    path: PathBuf,
    name: String,
    meta: BwfMetadata,
    problem: Option<String>,
}

struct Ready {
    take: TakeDto,
    file: PathBuf,
    meta: BwfMetadata,
    lanes: Vec<Lane>,
    names: Vec<String>,
}

/// `one_file`: the packs become further tracks of the take. If not, each pack gets a file of its
/// own, as long as the take.
pub fn place(
    shared: &Shared,
    wish: &Wish,
    one_file: bool,
    parent: &Path,
) -> Result<String, String> {
    if !parent.is_dir() {
        return Err(format!("{} is not there", parent.display()));
    }
    not_cancelled();
    let mut go = go_on(shared);
    if !go() {
        return Err("cancelled".into());
    }
    let (ready, _) = look(shared, wish)?;
    if ready.is_empty() {
        return Err(format!(
            "no file in that folder was recorded during a take of roll {}",
            wish.roll
        ));
    }
    let need: u64 = ready.iter().map(|r| room(r, one_file)).sum();
    if query_disk_space(parent).is_ok_and(|(free, _)| free < need) {
        return Err(format!(
            "not enough room there, {} are needed",
            size_text(need)
        ));
    }
    let known = lock(shared).copies.owed.known.clone();
    let mut known: MutexGuard<'_, Known> = super::whole(&known);
    let to = free_name(parent, NAME, &wish.roll);
    let mut building = to.clone().into_os_string();
    building.push(".incomplete");
    let building = PathBuf::from(building);
    // Left by one that was broken off. Only ever copies.
    let _ = fs::remove_dir_all(&building);
    let done = write_all(
        shared, &ready, one_file, &building, &wish.roll, &mut known, &mut go,
    );
    let done = done.and_then(|n| {
        fs::rename(&building, &to).map_err(|e| e.to_string())?;
        Ok(n)
    });
    if done.is_err() {
        let _ = fs::remove_dir_all(&building);
    }
    let files = done?;
    let takes = match ready.len() {
        1 => "1 take".to_owned(),
        n => format!("{n} takes"),
    };
    let files = if files == 1 {
        "1 file".into()
    } else {
        format!("{files} files")
    };
    Ok(format!(
        "{}: {files} for {takes}, the recordings are as they were",
        to.display()
    ))
}

/// Never too little: as if all were in 32 bits.
fn room(r: &Ready, one_file: bool) -> u64 {
    let own = if one_file {
        usize::from(r.meta.format.channels)
    } else {
        0
    };
    let tracks = own + r.lanes.iter().map(|l| l.names.len()).sum::<usize>();
    r.meta.frame_count * tracks as u64 * 4 + 65_536
}

/// A name nothing else in the folder has.
fn file_name(stem: &str, pack: Option<&str>, taken: &mut HashSet<String>) -> String {
    let base = match pack {
        Some(p) => sanitize_component(&format!("{stem}_{p}")),
        None => stem.to_owned(),
    };
    let mut name = format!("{base}.WAV");
    let mut n = 2;
    while !taken.insert(name.to_lowercase()) {
        name = format!("{base}_{n}.WAV");
        n += 1;
    }
    name
}

fn write_all(
    shared: &Shared,
    ready: &[Ready],
    one_file: bool,
    to: &Path,
    roll: &str,
    known: &mut Known,
    go: &mut dyn FnMut() -> bool,
) -> Result<usize, String> {
    fs::create_dir(to).map_err(|e| e.to_string())?;
    let mut list = RollManifest::begin(roll);
    let mut taken = HashSet::new();
    for (n, r) in (1..).zip(ready) {
        let text = format!(
            "Place by timecode: take {n} of {}, {}",
            ready.len(),
            r.take.filename
        );
        say(shared, Some(text));
        let stem = r.file.file_stem().unwrap_or_default().to_string_lossy();
        let mut write = |lanes: &[Lane], with_take: bool, pack: Option<&str>| {
            let name = file_name(&stem, pack, &mut taken);
            let file = to.join(&name);
            place_by_timecode(&r.file, lanes, with_take, &file, go).map_err(said)?;
            let sums = known.read(&file, go).map_err(said)?;
            list.upsert(MhlEntry::of_file(name, &file, &sums));
            Ok::<_, String>(())
        };
        if one_file {
            write(&r.lanes, true, None)?;
        } else {
            for (lane, name) in r.lanes.iter().zip(&r.names) {
                write(std::slice::from_ref(lane), false, Some(name))?;
            }
        }
    }
    list.write_to_dir(to).map_err(|e| e.to_string())?;
    Ok(list.entries.len())
}

/// Which file belongs to which take. Nothing is written.
#[tauri::command]
pub async fn look_for_packs(engine: State<'_, SharedEngine>, wish: Wish) -> Result<Plan, String> {
    let shared = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || look(&shared, &wish).map(|(_, plan)| plan))
        .await
        .map_err(|e| format!("looking for files failed: {e}"))?
}

/// Goes on after a take that begins meanwhile. `cancel_wrap_pack` stops it.
#[tauri::command]
pub async fn place_packs(
    engine: State<'_, SharedEngine>,
    wish: Wish,
    one_file: bool,
    to: String,
) -> Result<String, String> {
    let shared = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || {
        let done = place(&shared, &wish, one_file, Path::new(&to));
        say(&shared, None);
        done
    })
    .await
    .map_err(|e| format!("place by timecode failed: {e}"))?
}

#[cfg(test)]
#[path = "placed_tests.rs"]
mod tests;
