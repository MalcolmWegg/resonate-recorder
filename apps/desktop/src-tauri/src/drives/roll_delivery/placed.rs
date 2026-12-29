//! PLACE BODY PACKS: finds which files of other recorders belong to which take of a roll, by
//! timecode, and writes them out beside each other into a new folder (`rr_storage::place`).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use rr_bwf::{read_metadata, sanitize_component, BwfMetadata};
use rr_storage::{
    from_to, place_by_timecode, query_disk_space, Lane, MhlEntry, Piece, RollManifest,
};
use serde::{Deserialize, Serialize};
use tauri::State;

use super::pack::{free_name, go_on, not_cancelled, said, size_text};
use super::{say, Known};
use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::TakeDto;
use crate::system::stay_alive::lock;
use crate::timecode::tc_clock::{parse_frame_rate, samples_to_tc_str, tc_day_samples};

type Shared = Arc<Mutex<DesktopEngine>>;

const NAME: &str = "PLACED";
/// Folders in folders, no deeper than this.
const DEEPEST: usize = 6;
const MOST_FILES: usize = 5_000;
/// Files of one pack may overlap by this much, but not by more than a quarter of the shorter.
const TOUCH_SECS: i64 = 1;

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

fn is_wav(p: &Path) -> bool {
    let ends = |x: &str| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(x));
    ends("wav") || ends("bwf") || ends("rf64")
}

fn wavs(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    let mut dirs = vec![(folder.to_path_buf(), 0)];
    while let Some((dir, deep)) = dirs.pop() {
        let all = fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for f in all.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            let kind = f.file_type().map_err(|e| e.to_string())?;
            // Hidden ones are what a Mac leaves beside each file.
            if name.starts_with('.') || name.starts_with('$') || kind.is_symlink() {
                continue;
            }
            // What was made here before.
            let ours = name.starts_with(NAME) || name.starts_with("DELIVERY_");
            if kind.is_dir() && deep < DEEPEST && !ours {
                dirs.push((f.path(), deep + 1));
            } else if kind.is_file() && is_wav(&f.path()) {
                found.push(f.path());
            }
            if found.len() > MOST_FILES {
                return Err(format!(
                    "there are more than {MOST_FILES} files in it. Choose a smaller folder"
                ));
            }
        }
    }
    found.sort();
    Ok(found)
}

fn uid(m: &BwfMetadata) -> Option<&str> {
    m.ixml.as_ref().map(|x| x.file_uid.as_str())
}

fn start_of(m: &BwfMetadata) -> u64 {
    m.bext.as_ref().map_or(0, |b| b.time_reference)
}

/// 23.976 and 29.97 count time 0.1% slower than the clock on the wall.
fn is_slow(m: &BwfMetadata) -> Option<bool> {
    let rate = m.ixml.as_ref()?.speed.timecode_rate.clone();
    (!rate.is_empty())
        .then(|| rate.contains("1001") || rate.contains("976") || rate.contains(".97"))
}

/// The tracks of a pack, named so that one can tell whose they are.
fn names_of(p: &Pack) -> Vec<String> {
    let stem = p.path.file_stem().unwrap_or_default().to_string_lossy();
    let channels = usize::from(p.meta.format.channels);
    let named = |c: usize| {
        let x = p.meta.ixml.as_ref()?;
        let name = x.tracks.get(c)?.name.trim().to_owned();
        (!name.is_empty()).then_some(name)
    };
    let own = |c: usize| match channels {
        1 => stem.to_string(),
        _ => format!("{stem} {}", c + 1),
    };
    (0..channels)
        .map(|c| named(c).unwrap_or_else(|| own(c)))
        .collect()
}

/// Folder, tracks as they are named in the file, end.
type Kept<'a> = (Option<&'a Path>, Option<Vec<String>>, i64);

/// Files that can be one after the other on the same tracks: of one folder, with the same named
/// tracks, and not at the same time.
fn lanes_for(packs: &[&Pack], at: impl Fn(&Pack) -> i64, rate: u32) -> Vec<(Lane, String)> {
    let mut sorted: Vec<&&Pack> = packs.iter().collect();
    sorted.sort_by_key(|p| at(p));
    let mut kept: Vec<Kept<'_>> = Vec::new();
    let mut lanes: Vec<(Lane, String)> = Vec::new();
    for p in sorted {
        let tracks = p.meta.ixml.as_ref().map(|x| {
            let names = x.tracks.iter().map(|t| t.name.trim().to_owned());
            names.collect::<Vec<_>>()
        });
        let named = tracks.filter(|t| t.iter().any(|n| !n.is_empty()));
        let begin = at(p);
        let end = begin + i64::try_from(p.meta.frame_count).unwrap_or(0);
        let piece = Piece {
            path: p.path.clone(),
            at: begin,
        };
        let channels = usize::from(p.meta.format.channels);
        let touch = (TOUCH_SECS * i64::from(rate)).min((end - begin) / 4);
        let fits = (0..lanes.len()).find(|n| {
            let (dir, tracks, until) = &kept[*n];
            *dir == p.path.parent()
                && named.is_some()
                && *tracks == named
                && lanes[*n].0.names.len() == channels
                && begin + touch.min((*until - lanes[*n].0.pieces.last().map_or(0, |p| p.at)) / 4)
                    >= *until
        });
        if let Some(n) = fits {
            lanes[n].0.pieces.push(piece);
            kept[n].2 = end;
            continue;
        }
        let names = names_of(p);
        let called = if names.len() == 1 {
            names[0].clone()
        } else {
            let stem = p.path.file_stem().unwrap_or_default();
            stem.to_string_lossy().into_owned()
        };
        kept.push((p.path.parent(), named, end));
        let pieces = vec![piece];
        lanes.push((Lane { names, pieces }, called));
    }
    lanes
}

fn look(shared: &Shared, wish: &Wish) -> Result<(Vec<Ready>, Plan), String> {
    let (takes, folders) = {
        let g = lock(shared);
        let takes = g.state.takes.iter().rev();
        let takes = takes.filter(|t| t.roll == wish.roll && !t.false_take);
        (takes.cloned().collect::<Vec<_>>(), g.recorder.folders())
    };
    if takes.is_empty() {
        return Err(format!("roll {} has no takes", wish.roll));
    }
    let folder = Path::new(wish.folder.trim());
    let mut ready = Vec::new();
    let mut plans = Vec::new();
    for take in takes {
        let file = PathBuf::from(take.file_path.as_deref().unwrap_or_default());
        let meta = read_metadata(&file);
        plans.push(TakePlan {
            filename: take.filename.clone(),
            tc: take.tc_start.clone(),
            packs: Vec::new(),
            problem: meta.as_ref().err().map(ToString::to_string),
        });
        if let Ok(meta) = meta {
            ready.push((plans.len() - 1, take, file, meta));
        }
    }
    let Some((_, _, _, any)) = ready.first() else {
        return Err(format!("no file of roll {} can be read", wish.roll));
    };
    let fps = lock(shared).state.fps.clone();
    let frames = parse_frame_rate(&fps);
    let (rate, slow) = (any.format.sample_rate, is_slow(any));
    let own: HashSet<&str> = ready.iter().filter_map(|(.., m)| uid(m)).collect();

    let mut packs = Vec::new();
    for path in wavs(folder)? {
        // The recordings themselves are no packs.
        if folders.iter().any(|f| path.starts_with(f)) {
            continue;
        }
        let name = path.strip_prefix(folder).unwrap_or(&path);
        let name = name.display().to_string();
        let meta = match read_metadata(&path) {
            Ok(meta) => meta,
            Err(e) => {
                packs.push(Err(FoundFile {
                    name,
                    tc: String::new(),
                    secs: 0.0,
                    takes: 0,
                    problem: Some(format!("it cannot be read: {e}")),
                }));
                continue;
            }
        };
        if uid(&meta).is_some_and(|u| own.contains(u)) {
            continue;
        }
        let theirs = meta.format.sample_rate;
        let problem = if start_of(&meta) == 0 {
            Some("it has no timecode".to_owned())
        } else if theirs != rate {
            Some(format!("it has {theirs} Hz and the takes have {rate} Hz"))
        } else if meta.format.channels == 0 || meta.frame_count == 0 {
            Some("there is no sound in it".to_owned())
        } else if matches!((is_slow(&meta), slow), (Some(a), Some(b)) if a != b) {
            let x = meta.ixml.as_ref().map(|x| x.speed.timecode_rate.clone());
            let x = x.unwrap_or_default();
            Some(format!(
                "its frame rate ({x}) counts another time than that of the takes"
            ))
        } else {
            None
        };
        packs.push(Ok(Pack {
            path,
            name,
            meta,
            problem,
        }));
    }
    let day = tc_day_samples(frames, rate);
    let ahead = (wish.ahead_ms / 1_000.0 * f64::from(rate)).round() as i64;
    let begins =
        |p: &Pack, take: &BwfMetadata| from_to(start_of(take), start_of(&p.meta), day) - ahead;
    let overlap = |p: &Pack, take: &BwfMetadata| {
        let at = begins(p, take);
        let end = at + i64::try_from(p.meta.frame_count).unwrap_or(0);
        end > 0 && at < i64::try_from(take.frame_count).unwrap_or(0)
    };
    let good: Vec<&Pack> = packs
        .iter()
        .flatten()
        .filter(|p| p.problem.is_none())
        .collect();
    let mut all = Vec::new();
    for (n, take, file, meta) in ready.iter().cloned() {
        if meta.format.sample_rate != rate {
            let hz = meta.format.sample_rate;
            plans[n].problem = Some(format!("it has {hz} Hz and the others have {rate} Hz"));
            continue;
        }
        let here: Vec<&Pack> = good.iter().copied().filter(|p| overlap(p, &meta)).collect();
        let lanes = lanes_for(&here, |p| begins(p, &meta), rate);
        let long = i64::try_from(meta.frame_count).unwrap_or(i64::MAX).max(1);
        let covers = |lane: &Lane| {
            let of = |p: &Piece| {
                let pack = here.iter().find(|h| h.path == p.path);
                let frames = pack.map_or(0, |h| h.meta.frame_count as i64);
                (p.at + frames).min(long) - p.at.max(0)
            };
            let sum: i64 = lane.pieces.iter().map(of).sum();
            // Not 100 if anything is missing.
            (sum * 100 / long).clamp(0, 100) as u8
        };
        plans[n].packs = lanes
            .iter()
            .map(|(l, name)| (name.clone(), covers(l)))
            .collect();
        if !lanes.is_empty() {
            let (lanes, names) = lanes.into_iter().unzip();
            all.push(Ready {
                take,
                file,
                meta,
                lanes,
                names,
            });
        }
    }
    let files = packs.iter().map(|p| match p {
        Err(f) => f.clone(),
        Ok(p) => FoundFile {
            name: p.name.clone(),
            tc: samples_to_tc_str(start_of(&p.meta), frames, p.meta.format.sample_rate),
            secs: p.meta.duration_secs(),
            takes: match p.problem {
                None => ready.iter().filter(|(.., m)| overlap(p, m)).count(),
                Some(_) => 0,
            },
            problem: p.problem.clone(),
        },
    });
    let files = files.collect();
    Ok((
        all,
        Plan {
            files,
            takes: plans,
        },
    ))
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
