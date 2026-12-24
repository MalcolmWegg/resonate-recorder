use std::path::{Path, PathBuf};
use std::process::Command;

use super::BUILT_IN;

pub fn mount_of(folder: &Path) -> Option<PathBuf> {
    let folder = folder.canonicalize().ok()?;
    // /Volumes/NAME, or the computer's own drive.
    let own = || Some(PathBuf::from("/"));
    let rest = folder.strip_prefix("/Volumes").ok();
    rest.and_then(|r| r.components().next())
        .map(|name| Path::new("/Volumes").join(name))
        .or_else(own)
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
