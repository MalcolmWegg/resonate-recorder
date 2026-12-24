//! Fetches the Windows installer of a newer build, after the user has confirmed it.
//!
//! Only from this project's own release page, and only if size and SHA-256 are the ones the
//! page gave. Anything else is thrown away.

use std::fs::File;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::updater::{curl, ReleaseAsset, ReleaseInfo};

const DOWNLOADS: &str = "https://github.com/MalcolmWegg/resonate-recorder/releases/download/";
const MAX_BYTES: u64 = 500 * 1024 * 1024;

/// How this copy was installed. The other kind would install it a second time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallerKind {
    Setup,
    Msi,
}

impl InstallerKind {
    fn suffix(self) -> &'static str {
        match self {
            Self::Setup => "_x64-setup.exe",
            Self::Msi => "_x64_en-US.msi",
        }
    }

    fn file_name(self) -> &'static str {
        match self {
            Self::Setup => "resonate-recorder-setup.exe",
            Self::Msi => "resonate-recorder.msi",
        }
    }
}

/// `None` while the release does not have it (yet), or gives no checksum for it.
pub fn find_installer(release: &ReleaseInfo, kind: InstallerKind) -> Option<&ReleaseAsset> {
    release.assets.iter().find(|a| {
        a.name.ends_with(kind.suffix())
            && a.sha256.as_ref().is_some_and(|h| h.len() == 64)
            && (1..=MAX_BYTES).contains(&a.size_bytes)
    })
}

/// Download `asset` into `dir` and check it. The file is there only if it is right.
pub fn download_installer(
    asset: &ReleaseAsset,
    kind: InstallerKind,
    dir: &Path,
) -> Result<PathBuf, String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/.-_:%+".contains(c);
    if !asset.download_url.starts_with(DOWNLOADS) || !asset.download_url.chars().all(plain) {
        return Err("it is not on the release page of Resonate Recorder".to_owned());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("no folder for the download: {e}"))?;
    // The name is ours, not the network's.
    let target = dir.join(kind.file_name());
    let part = target.with_extension("part");
    let _ = std::fs::remove_file(&target);
    let status = curl()
        .args(["--fail", "--silent", "--location", "--proto", "=https"])
        .args(["--connect-timeout", "20"])
        // Slow is fine; a connection that has stopped is not.
        .args(["--speed-limit", "500", "--speed-time", "30"])
        .args(["--max-filesize", &asset.size_bytes.to_string()])
        .args(["--user-agent", "ResonateRecorder-UpdateCheck", "--output"])
        .arg(&part)
        .arg(&asset.download_url)
        .status()
        .map_err(|e| format!("the download program curl did not start: {e}"))?;
    let checked = if status.success() {
        check_file(&part, asset)
    } else {
        Err(match status.code() {
            Some(22) => "the release page does not have the file".to_owned(),
            Some(23) => "the disk is full or cannot be written".to_owned(),
            _ => "the download broke off".to_owned(),
        })
    };
    let done = checked.and_then(|()| {
        std::fs::rename(&part, &target).map_err(|e| format!("the download was not saved: {e}"))
    });
    if let Err(e) = done {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    Ok(target)
}

fn check_file(path: &Path, asset: &ReleaseAsset) -> Result<(), String> {
    let mut file = File::open(path).map_err(|e| format!("the download cannot be read: {e}"))?;
    let mut hash = Sha256::new();
    let size = std::io::copy(&mut file, &mut hash)
        .map_err(|e| format!("the download cannot be read: {e}"))?;
    let hex: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if size != asset.size_bytes || Some(&hex) != asset.sha256.as_ref() {
        return Err("the download is damaged".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"{"tag_name":"v0.1.5-dev.16","html_url":"https://x","assets":[
      {"name":"R_0.1.5_amd64.deb","browser_download_url":"https://x/deb","size":3,"digest":"sha256:00"},
      {"name":"R_0.1.5_x64-setup.exe","browser_download_url":"https://x/exe","size":3,
       "digest":"sha256:BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"},
      {"name":"R_0.1.5_x64_en-US.msi","browser_download_url":"https://x/msi","size":3}]}"#;

    #[test]
    fn takes_the_installer_this_copy_came_from_and_only_with_a_checksum() {
        let release = crate::parse_release_json(PAGE).expect("release");
        let setup = find_installer(&release, InstallerKind::Setup).expect("setup");
        assert_eq!(setup.download_url, "https://x/exe");
        assert_eq!(find_installer(&release, InstallerKind::Msi), None);
    }

    #[test]
    fn a_damaged_or_foreign_file_is_never_kept() {
        let release = crate::parse_release_json(PAGE).expect("release");
        let setup = find_installer(&release, InstallerKind::Setup).expect("setup");
        let dir = std::env::temp_dir().join(format!("rr-installer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("folder");
        let file = dir.join("f");
        std::fs::write(&file, "abc").expect("write");
        assert_eq!(check_file(&file, setup), Ok(()));
        std::fs::write(&file, "abd").expect("write");
        assert!(check_file(&file, setup).is_err(), "one letter differs");
        std::fs::write(&file, "ab").expect("write");
        assert!(check_file(&file, setup).is_err(), "too short");
        assert!(
            download_installer(setup, InstallerKind::Setup, &dir).is_err(),
            "an address that is not ours"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
