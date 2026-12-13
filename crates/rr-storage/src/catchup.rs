//! 1-Click Catch-Up Sync (`docs/RELIABILITY_AND_DPC.md` §4.5 & §5.2):
//! compares Primary vs Backup (or newly inserted SD / 3rd mirror), copies missing or corrupted
//! files atomically, verifies read-back SHA-256 digests, and refreshes `.mhl`/`.sha256` manifests.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::checksum::hash_file_readback;
use crate::error::Result;
use crate::mhl::{MhlEntry, RollManifest};
use crate::mirror::copy_and_verify;

/// Summary of a Catch-Up Sync pass from Primary -> Backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatchUpReport {
    pub files_scanned: usize,
    pub files_copied: usize,
    pub files_already_verified: usize,
    pub bytes_copied: u64,
    pub copied_paths: Vec<PathBuf>,
}

/// Synchronize all media/metadata files from `primary_root` to `backup_root`, verifying every
/// file byte-for-byte with SHA-256 and writing updated Roll `.mhl` + `.sha256` manifests.
pub fn run_catchup_sync(
    primary_root: &Path,
    backup_root: &Path,
    roll_name: Option<&str>,
) -> Result<CatchUpReport> {
    fs::create_dir_all(backup_root)?;
    let mut files = Vec::new();
    collect_files_recursive(primary_root, primary_root, &mut files)?;
    files.sort();

    let mut files_copied = 0usize;
    let mut files_already_verified = 0usize;
    let mut bytes_copied = 0u64;
    let mut copied_paths = Vec::new();
    let mut manifest = roll_name.map(|r| RollManifest::new(r, "2026-01-01T00:00:00Z"));

    for rel in &files {
        // Skip temporary staging files and old manifests (regenerated cleanly below)
        let ext = rel.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext.eq_ignore_ascii_case("tmp")
            || ext.eq_ignore_ascii_case("rr-copy-tmp")
            || ext.eq_ignore_ascii_case("mhl")
            || ext.eq_ignore_ascii_case("sha256")
        {
            continue;
        }

        let src = primary_root.join(rel);
        let dst = backup_root.join(rel);
        let src_cs = hash_file_readback(&src)?;

        let need_copy = if dst.exists() {
            match hash_file_readback(&dst) {
                Ok(dst_cs) => dst_cs.sha256_hex != src_cs.sha256_hex,
                Err(_) => true,
            }
        } else {
            true
        };

        if need_copy {
            copy_and_verify(&src, &dst)?;
            files_copied += 1;
            bytes_copied = bytes_copied.saturating_add(src_cs.file_size_bytes);
            copied_paths.push(rel.clone());
        } else {
            files_already_verified += 1;
        }

        if let Some(m) = manifest.as_mut() {
            if ext.eq_ignore_ascii_case("wav") || ext.eq_ignore_ascii_case("rf64") {
                m.upsert(MhlEntry::from_checksums(
                    rel.to_string_lossy().to_string(),
                    &src_cs,
                ));
            }
        }
    }

    if let Some(m) = manifest {
        m.write_to_dir(primary_root)?;
        m.write_to_dir(backup_root)?;
    }

    Ok(CatchUpReport {
        files_scanned: files_copied + files_already_verified,
        files_copied,
        files_already_verified,
        bytes_copied,
        copied_paths,
    })
}

fn collect_files_recursive(root: &Path, current: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    if !current.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let path = entry.path();
        let meta = entry.metadata()?;
        if meta.is_dir() {
            collect_files_recursive(root, &path, out)?;
        } else if meta.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_path_buf());
            }
        }
    }
    Ok(())
}
