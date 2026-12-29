//! What is on the third drive. Kept on the main drive, beside the take list.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rr_bwf::sanitize_component;
use rr_storage::StreamHasher;
use serde::{Deserialize, Serialize};

use crate::drives::cards::Entry;
use crate::system::safe_file;

/// Lies in the folder that was chosen, and in each copy in it.
const MARK: &str = ".resonate-copy.json";
const FILE: &str = "third.json";
/// Left out: it can be made again, or it is of use on the main drive only.
const LEFT_OUT: [&str; 7] = [
    "cache",
    FILE,
    "third.json.bak",
    "third.json.tmp",
    MARK,
    "System Volume Information",
    "lost+found",
];
/// Copies with the same name, of folders on other drives or computers.
const NAMES_TO_TRY: usize = 50;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Mark {
    id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Book {
    /// Of the recording folder. The folder with its copy has the same.
    pub id: String,
    /// The place that everything below is about.
    pub place: String,
    /// By `cards::key`.
    pub takes: BTreeMap<String, Entry>,
    /// All other files, by their path below the folder: length and time when they were copied.
    pub files: BTreeMap<String, (u64, u64)>,
}

fn path(main: &Path) -> PathBuf {
    main.join(".resonate").join(FILE)
}

fn new_id(of: &Path) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |d| d.as_nanos());
    let mut h = StreamHasher::new();
    h.update(format!("{now} {} {}", std::process::id(), of.display()).as_bytes());
    h.finalize().sha256_hex.chars().take(24).collect()
}

fn mark_of(folder: &Path) -> Option<String> {
    safe_file::read::<Mark>(&folder.join(MARK)).map(|m| m.id)
}

fn put_mark(folder: &Path, id: &str) -> Result<(), String> {
    safe_file::save(&folder.join(MARK), &Mark { id: id.to_owned() })
}

/// Make `dir` a place for copies, or go on with one that is. Returns its ID.
pub fn begin_place(dir: &Path) -> Result<String, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    if let Some(id) = mark_of(dir).filter(|id| !id.is_empty()) {
        return Ok(id);
    }
    let id = new_id(dir);
    put_mark(dir, &id)?;
    Ok(id)
}

pub fn is_place(dir: &Path, id: &str) -> bool {
    !id.is_empty() && mark_of(dir).as_deref() == Some(id)
}

impl Book {
    pub fn load(main: &Path) -> Self {
        let mut book: Self = safe_file::read_either(&path(main)).unwrap_or_default();
        if book.id.is_empty() {
            book.id = new_id(main);
        }
        book
    }

    pub fn save(&self, main: &Path) -> Result<(), String> {
        // Never create a drive that is not connected.
        fs::metadata(main).map_err(|e| e.to_string())?;
        safe_file::save(&path(main), self)
    }

    /// The folder in `dir` with the copy of `main`. It is made if there is none.
    pub fn folder(&self, dir: &Path, main: &Path) -> Result<PathBuf, String> {
        let name = main.file_name().map(|n| n.to_string_lossy().into_owned());
        let name = sanitize_component(&name.unwrap_or_else(|| "Recordings".into()));
        for n in 1..=NAMES_TO_TRY {
            let at = dir.join(match n {
                1 => name.clone(),
                n => format!("{name} ({n})"),
            });
            match (mark_of(&at), at.exists()) {
                (Some(id), _) if id == self.id => return Ok(at),
                (None, false) => {
                    fs::create_dir(&at).map_err(|e| e.to_string())?;
                    put_mark(&at, &self.id)?;
                    return Ok(at);
                }
                // Somebody else's.
                _ => {}
            }
        }
        Err(format!("there are too many folders called {name} on it"))
    }
}

fn time(at: std::io::Result<SystemTime>) -> u64 {
    let at = at.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    at.map_or(0, |d| d.as_millis() as u64)
}

pub fn stamp(file: &Path) -> Option<(u64, u64)> {
    let m = file.metadata().ok().filter(|m| m.is_file())?;
    Some((m.len(), time(m.modified())))
}

/// Every file below `main` that belongs into the copy, by its path with `/`.
pub fn files_in(main: &Path) -> std::io::Result<BTreeMap<String, (u64, u64)>> {
    let mut all = BTreeMap::new();
    let mut dirs = vec![(main.to_path_buf(), String::new())];
    while let Some((dir, below)) = dirs.pop() {
        for f in fs::read_dir(&dir)? {
            let f = f?;
            let name = f.file_name().to_string_lossy().into_owned();
            let left_out = LEFT_OUT.contains(&&*name)
                || name.starts_with('$')
                || name.starts_with(".resonate-")
                || name.starts_with(".Trash")
                || name.ends_with(".tmp")
                || name.ends_with("-tmp")
                || name.ends_with("-shm");
            // A link could lead anywhere.
            let kind = f.file_type()?;
            if left_out || kind.is_symlink() {
                continue;
            }
            let path = format!("{below}{name}");
            if kind.is_dir() {
                dirs.push((f.path(), format!("{path}/")));
            } else if let Some(stamp) = stamp(&f.path()) {
                all.insert(path, stamp);
            }
        }
    }
    Ok(all)
}
