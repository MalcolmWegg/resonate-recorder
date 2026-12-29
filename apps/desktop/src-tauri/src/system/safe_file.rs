//! Small JSON files that must survive a power cut: written beside the old one, then swapped in.
//! The old file stays as a second copy.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{de::DeserializeOwned, Serialize};

pub fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// The file as it was one save earlier.
pub fn older(path: &Path) -> PathBuf {
    path.with_extension("json.bak")
}

/// The file, or the copy from one save earlier if it is damaged.
pub fn read_either<T: DeserializeOwned>(path: &Path) -> Option<T> {
    read(path).or_else(|| read(&older(path)))
}

/// There is something, readable or not.
pub fn is_there(path: &Path) -> bool {
    path.exists() || older(path).exists()
}

/// Write to a temp file, then rename. A damaged file never takes the place of the good copy.
/// Seen once on an overloaded computer: the file was gone before it was renamed. So once more.
pub fn save<T: Serialize + DeserializeOwned>(path: &Path, value: &T) -> Result<(), String> {
    let json = serde_json::to_string_pretty(value).map_err(|e| format!("encode settings: {e}"))?;
    write::<T>(path, &json).or_else(|_| write::<T>(path, &json))
}

fn write<T: DeserializeOwned>(path: &Path, json: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("create settings dir: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut file = fs::File::create(&tmp).map_err(|e| format!("write settings: {e}"))?;
    // Without the sync a power cut can leave an empty file behind.
    file.write_all(json.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("write settings: {e}"))?;
    drop(file);
    if read::<T>(path).is_some() {
        fs::rename(path, older(path)).map_err(|e| format!("keep old settings: {e}"))?;
    }
    fs::rename(&tmp, path).map_err(|e| format!("save settings: {e}"))
}

/// Take the file and its older copy away.
pub fn remove(path: &Path) -> Result<(), String> {
    for p in [path.to_path_buf(), older(path)] {
        match fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("remove {}: {e}", p.display()));
            }
            _ => {}
        }
    }
    Ok(())
}
