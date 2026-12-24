//! Catch-Up Sync (`docs/RELIABILITY_AND_DPC.md` §4.5 & §5.2): bring a drive that was away up to
//! date. A copy is read back from its drive before it counts, and nothing is ever overwritten:
//! what was in its place is kept in a folder beside it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use rr_bwf::{extended_windows_path, resolve_collision};
use serde::{Deserialize, Serialize};

use crate::checksum::{hash_file_while, FileChecksums, StreamHasher};
use crate::error::{Result, StorageError};
use crate::health::query_disk_space;
use crate::mhl::{MhlEntry, RollManifest};

/// Folders whose files are not part of the delivery.
pub const SET_ASIDE: [&str; 3] = ["_DeletedTakes", "_AlwaysRecord", REPLACED];
/// Where a file goes that a good copy took the place of.
pub const REPLACED: &str = "_Replaced";
/// Left free on the drive that is copied to.
const SPARE_BYTES: u64 = 256 * 1024 * 1024;
/// Written out in steps, so that a take that begins meanwhile never finds the drive busy with
/// gigabytes that were only in memory.
const SYNC_EVERY: u64 = 32 * 1024 * 1024;

/// Summary of a Catch-Up Sync pass from Primary -> Backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatchUpReport {
    pub files_scanned: usize,
    pub files_copied: usize,
    pub files_already_verified: usize,
    pub bytes_copied: u64,
    pub copied_paths: Vec<PathBuf>,
}

/// What [`copy_checked`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Copied {
    /// The same file was there already.
    WasThere(FileChecksums),
    New(FileChecksums),
}

impl Copied {
    pub fn checksums(&self) -> &FileChecksums {
        match self {
            Self::WasThere(cs) | Self::New(cs) => cs,
        }
    }
}

/// Copy `src` to `dst` on another drive and read the copy back from there.
///
/// `expected` is the SHA-256 the file had when it was recorded: a source that went bad since is
/// refused, so it can never take the place of a good copy. A different file in the place of
/// `dst` is moved to [`REPLACED`] under `dst_root`. `go_on` as in [`hash_file_while`].
pub fn copy_checked(
    src: &Path,
    dst: &Path,
    dst_root: &Path,
    expected: Option<&str>,
    go_on: &mut dyn FnMut() -> bool,
) -> Result<Copied> {
    // A drive that is not there must not become a folder on the system drive.
    fs::metadata(dst_root)?;
    let (src, dst) = (extended_windows_path(src), extended_windows_path(dst));
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    if dst.exists() {
        let there = match hash_file_while(&dst, go_on) {
            Ok(cs) => Some(cs),
            Err(StorageError::Stopped) => return Err(StorageError::Stopped),
            // What cannot be read is no copy.
            Err(_) => None,
        };
        let same = match (&there, expected) {
            (Some(cs), Some(want)) => cs.sha256_hex.eq_ignore_ascii_case(want),
            (Some(cs), None) => cs.sha256_hex == hash_file_while(&src, go_on)?.sha256_hex,
            (None, _) => false,
        };
        if let Some(cs) = there.filter(|_| same) {
            return Ok(Copied::WasThere(cs));
        }
    }
    let size = fs::metadata(&src)?.len();
    if query_disk_space(dst_root).is_ok_and(|(free, _)| free < size.saturating_add(SPARE_BYTES)) {
        let why = format!("not enough room on {}", dst_root.display());
        return Err(io::Error::new(io::ErrorKind::StorageFull, why).into());
    }
    let mut tmp = dst.as_os_str().to_owned();
    tmp.push(".rr-copy-tmp");
    let tmp = PathBuf::from(tmp);
    let copied = write_copy(&src, &tmp, expected, go_on).and_then(|sent| {
        let back = hash_file_while(&tmp, go_on)?;
        if back != sent {
            return Err(StorageError::ChecksumMismatch {
                path: dst.clone(),
                expected: sent.sha256_hex,
                actual: back.sha256_hex,
            });
        }
        if dst.exists() {
            let aside = dst_root.join(REPLACED);
            fs::create_dir_all(&aside)?;
            let name = dst.file_name().unwrap_or_default();
            fs::rename(&dst, resolve_collision(&aside.join(name)))?;
        }
        fs::rename(&tmp, &dst)?;
        Ok(Copied::New(back))
    });
    if copied.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    copied
}

/// Returns the checksums of what was read from the source.
fn write_copy(
    src: &Path,
    tmp: &Path,
    expected: Option<&str>,
    go_on: &mut dyn FnMut() -> bool,
) -> Result<FileChecksums> {
    let mut from = File::open(src)?;
    let mut to = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(tmp)?;
    let mut hasher = StreamHasher::new();
    let mut buf = vec![0u8; 1024 * 1024];
    let mut in_memory = 0;
    loop {
        if !go_on() {
            return Err(StorageError::Stopped);
        }
        let n = from.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        to.write_all(&buf[..n])?;
        in_memory += n as u64;
        if in_memory >= SYNC_EVERY {
            to.sync_data()?;
            in_memory = 0;
        }
    }
    let sums = hasher.finalize();
    if let Some(want) = expected.filter(|w| !sums.sha256_hex.eq_ignore_ascii_case(w)) {
        return Err(StorageError::ChecksumMismatch {
            path: src.to_path_buf(),
            expected: want.to_owned(),
            actual: sums.sha256_hex,
        });
    }
    // The date of the recording, not of the copy. Not every drive takes it.
    if let Ok(at) = from.metadata().and_then(|m| m.modified()) {
        let _ = to.set_modified(at);
    }
    to.sync_all()?;
    Ok(sums)
}

/// Synchronize all media/metadata files from `primary_root` to `backup_root`, verifying every
/// file byte-for-byte with SHA-256 and writing updated Roll `.mhl` + `.sha256` manifests.
pub fn run_catchup_sync(
    primary_root: &Path,
    backup_root: &Path,
    roll_name: Option<&str>,
) -> Result<CatchUpReport> {
    let mut files = Vec::new();
    collect_files_recursive(primary_root, primary_root, &mut files)?;
    files.sort();

    let mut report = CatchUpReport {
        files_scanned: 0,
        files_copied: 0,
        files_already_verified: 0,
        bytes_copied: 0,
        copied_paths: Vec::new(),
    };
    let mut manifest = roll_name.map(RollManifest::begin);

    for rel in &files {
        // Skip temporary staging files and old manifests (regenerated cleanly below)
        let ext = rel.extension().and_then(|e| e.to_str()).unwrap_or("");
        let is = |list: &[&str]| list.iter().any(|x| ext.eq_ignore_ascii_case(x));
        if is(&["tmp", "rr-copy-tmp", "mhl", "sha256"]) {
            continue;
        }
        let (src, dst) = (primary_root.join(rel), backup_root.join(rel));
        let done = copy_checked(&src, &dst, backup_root, None, &mut || true)?;
        report.files_scanned += 1;
        match &done {
            Copied::New(cs) => {
                report.files_copied += 1;
                report.bytes_copied = report.bytes_copied.saturating_add(cs.file_size_bytes);
                report.copied_paths.push(rel.clone());
            }
            Copied::WasThere(_) => report.files_already_verified += 1,
        }
        if let Some(m) = manifest.as_mut().filter(|_| is(&["wav", "rf64"])) {
            m.upsert(MhlEntry::of_file(
                rel.to_string_lossy(),
                &src,
                done.checksums(),
            ));
        }
    }

    if let Some(m) = manifest {
        m.write_to_dir(primary_root)?;
        m.write_to_dir(backup_root)?;
    }
    Ok(report)
}

fn collect_files_recursive(root: &Path, current: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    if !current.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let path = entry.path();
        let meta = entry.metadata()?;
        let aside = SET_ASIDE.iter().any(|a| entry.file_name() == *a);
        if meta.is_dir() && !aside {
            collect_files_recursive(root, &path, out)?;
        } else if meta.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_path_buf());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod catchup_tests {
    use crate::checksum::hash_file_readback;

    use super::*;

    fn drives(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("rr-catch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (a, b) = (base.join("a"), base.join("b"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        (base, a, b)
    }

    #[test]
    fn a_damaged_original_never_takes_the_place_of_a_good_copy() {
        let (base, a, b) = drives("bad");
        fs::write(a.join("t.wav"), b"good sound").unwrap();
        let good = hash_file_readback(&a.join("t.wav")).unwrap().sha256_hex;
        fs::write(b.join("t.wav"), b"good sound").unwrap();
        fs::write(a.join("t.wav"), b"good so").unwrap();
        let (src, dst) = (a.join("t.wav"), b.join("t.wav"));
        let done = copy_checked(&src, &dst, &b, Some(&good), &mut || true).unwrap();
        assert!(
            matches!(done, Copied::WasThere(_)),
            "the copy is the good one"
        );

        fs::remove_file(&dst).unwrap();
        let e = copy_checked(&src, &dst, &b, Some(&good), &mut || true).unwrap_err();
        assert!(matches!(e, StorageError::ChecksumMismatch { .. }), "{e}");
        assert_eq!(fs::read_dir(&b).unwrap().count(), 0, "nothing left behind");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn what_was_there_is_kept_and_the_copy_has_the_date_of_the_take() {
        let (base, a, b) = drives("kept");
        fs::write(a.join("t.wav"), b"whole take").unwrap();
        fs::write(b.join("t.wav"), b"whole").unwrap();
        let (src, dst) = (a.join("t.wav"), b.join("t.wav"));
        let past = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        File::options()
            .write(true)
            .open(&src)
            .and_then(|f| f.set_modified(past))
            .unwrap();
        let done = copy_checked(&src, &dst, &b, None, &mut || true).unwrap();
        assert!(matches!(done, Copied::New(_)));
        assert_eq!(fs::read(&dst).unwrap(), b"whole take");
        assert_eq!(fs::metadata(&dst).unwrap().modified().unwrap(), past);
        assert_eq!(fs::read(b.join(REPLACED).join("t.wav")).unwrap(), b"whole");
        // Stopped half-way: as if it had never begun.
        fs::remove_file(&dst).unwrap();
        let e = copy_checked(&src, &dst, &b, None, &mut || false).unwrap_err();
        assert!(matches!(e, StorageError::Stopped) && !dst.exists());
        assert!(!b.join("t.wav.rr-copy-tmp").exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_drive_that_is_not_there_is_not_made_up() {
        let (base, a, b) = drives("gone");
        fs::write(a.join("t.wav"), b"x").unwrap();
        fs::remove_dir_all(&b).unwrap();
        assert!(run_catchup_sync(&a, &b, None).is_err());
        assert!(!b.exists());
        let _ = fs::remove_dir_all(&base);
    }
}
