use std::path::{Path, PathBuf};
use std::process::Command;

use super::{Volume, BUILT_IN};

pub fn mount_of(folder: &Path) -> Option<PathBuf> {
    let folder = folder.canonicalize().ok()?;
    // /Volumes/NAME, or the computer's own drive.
    let own = || Some(PathBuf::from("/"));
    let rest = folder.strip_prefix("/Volumes").ok();
    rest.and_then(|r| r.components().next())
        .map(|name| Path::new("/Volumes").join(name))
        .or_else(own)
}

/// macOS keeps two drives of the same name apart in `/Volumes` by itself, so the name is enough
/// to see that another one is there. Two cards of one name, one after the other, look the same.
fn volume(at: PathBuf) -> Option<Volume> {
    let label = at.file_name()?.to_string_lossy().into_owned();
    Some(Volume {
        id: format!("name:{label}"),
        label,
        file_system: String::new(),
        at,
    })
}

pub fn volume_of(folder: &Path) -> Option<Volume> {
    volume(mount_of(folder)?)
}

pub fn mounted() -> Vec<Volume> {
    let all = std::fs::read_dir("/Volumes")
        .into_iter()
        .flatten()
        .flatten();
    all.filter_map(|v| volume(v.path())).collect()
}

pub fn can_eject(folder: &Path) -> Result<(), String> {
    match mount_of(folder) {
        Some(at) if at != Path::new("/") => Ok(()),
        Some(_) => Err(BUILT_IN.into()),
        None => Err("the drive does not answer".into()),
    }
}

pub fn eject(folder: &Path) -> Result<(), String> {
    let at = mount_of(folder).ok_or("the drive does not answer")?;
    let out = Command::new("diskutil")
        .arg("eject")
        .arg(&at)
        .output()
        .map_err(|e| format!("diskutil cannot be run: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let text = [out.stdout, out.stderr].concat();
    Err(String::from_utf8_lossy(&text).trim().to_owned())
}

pub fn format_card(at: &Path, name: &str) -> Result<(), String> {
    can_eject(at)?;
    let name = if name.is_empty() { "CARD" } else { name };
    let out = Command::new("diskutil")
        .args(["eraseVolume", "ExFAT", name])
        .arg(at)
        .output()
        .map_err(|e| format!("diskutil cannot be run: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let text = [out.stdout, out.stderr].concat();
    Err(String::from_utf8_lossy(&text).trim().to_owned())
}
