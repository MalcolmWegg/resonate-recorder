//! The folders and drives takes are recorded to.

use super::{DiskRecorder, StoragePathsDto};
use crate::cart::types::DriveDto;
use crate::drives::drive_space::{drive_dto, room_on, Room};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Windows would record into a folder with a longer path, but not keep the take list there or
/// say how much room is left.
pub(super) const LONGEST_FOLDER: usize = 230;

pub(crate) fn fits_windows(folder: &str) -> Result<(), String> {
    let n = folder.encode_utf16().count();
    if cfg!(windows) && n > LONGEST_FOLDER {
        return Err(format!(
            "This folder's path has {n} characters and Windows needs {LONGEST_FOLDER} or fewer. Choose one closer to the top of the drive"
        ));
    }
    Ok(())
}

/// Portable bundles (with `portable.flag` beside the app) record next to the app; installed
/// builds record to the user's Documents — never into the install folder (e.g. `/usr/bin`).
pub(super) fn default_primary_dir() -> PathBuf {
    // Unit tests must never read or write the developer's real recordings folder.
    // Each engine gets its own, so tests running side by side do not share a session.
    if cfg!(test) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        return std::env::temp_dir().join(format!("rr-test-default-{}-{n}", std::process::id()));
    }
    if let Some(parent) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .filter(|dir| dir.join(rr_storage::PORTABLE_FLAG_FILENAME).is_file())
    {
        let candidate = parent.join("ResonateRecordings");
        if std::fs::create_dir_all(&candidate).is_ok() {
            return candidate;
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let docs = PathBuf::from(home)
            .join("Documents")
            .join("ResonateRecordings");
        if std::fs::create_dir_all(&docs).is_ok() {
            return docs;
        }
    }
    std::env::temp_dir().join("ResonateRecordings")
}

/// Two names for one folder, for example through a link or a mapped drive.
pub(crate) fn same_folder(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

impl DiskRecorder {
    pub fn storage_paths(&self) -> StoragePathsDto {
        StoragePathsDto {
            primary_dir: self.primary_dir.display().to_string(),
            backup_dir: self.backup_dir.as_ref().map(|p| p.display().to_string()),
        }
    }

    pub fn set_storage_paths(
        &mut self,
        primary_dir: String,
        backup_dir: Option<String>,
    ) -> Result<StoragePathsDto, String> {
        if self.active.is_some() {
            return Err("Live-Roll Lock: cannot change recording folders while recording".into());
        }
        let trimmed = primary_dir.trim();
        if trimmed.is_empty() {
            return Err("Primary recording directory cannot be empty".into());
        }
        let folders = std::iter::once(trimmed).chain(backup_dir.as_deref().map(str::trim));
        for f in folders {
            fits_windows(f)?;
        }
        let primary = PathBuf::from(trimmed);
        std::fs::create_dir_all(&primary)
            .map_err(|e| format!("Cannot access primary dir '{}': {e}", primary.display()))?;
        let backup = match backup_dir.as_deref().map(str::trim) {
            Some(b) if !b.is_empty() => {
                let bp = PathBuf::from(b);
                std::fs::create_dir_all(&bp)
                    .map_err(|e| format!("Cannot access backup dir '{}': {e}", bp.display()))?;
                Some(bp)
            }
            _ => None,
        };
        if backup.as_deref().is_some_and(|b| same_folder(&primary, b)) {
            return Err("The backup folder is the same as the recording folder. Pick another one, best on another drive".into());
        }
        self.primary_dir = primary;
        self.backup_dir = backup;
        self.rooms.clear();
        Ok(self.storage_paths())
    }

    /// The recording folders, main first.
    pub fn folders(&self) -> Vec<PathBuf> {
        let main = std::iter::once(&self.primary_dir);
        main.chain(self.backup_dir.as_ref()).cloned().collect()
    }

    pub fn set_rooms(&mut self, rooms: Vec<(PathBuf, Room)>) {
        self.rooms = rooms;
    }

    /// Free space per folder, main first. Asks the drive only if nobody has yet.
    pub fn rooms(&mut self) -> Vec<(PathBuf, Room)> {
        let known = |f: &PathBuf| self.rooms.iter().find(|(k, _)| k == f).map(|(_, r)| *r);
        self.rooms = self
            .folders()
            .into_iter()
            .map(|f| {
                let room = known(&f).unwrap_or_else(|| room_on(&f));
                (f, room)
            })
            .collect();
        self.rooms.clone()
    }

    /// Free space and record time left at `bytes_per_sec`, per drive.
    /// `read_back` = takes read back without a fault on the main drive and on the backup.
    pub fn build_drive_dtos(&mut self, read_back: [usize; 2], bytes_per_sec: u64) -> Vec<DriveDto> {
        let status = self.active_status();
        let failed = |main: bool| {
            status.as_ref().is_some_and(|s| {
                let drive = if main {
                    Some(&s.main)
                } else {
                    s.backup.as_ref()
                };
                drive.is_some_and(|d| d.error().is_some() || d.trouble().is_some())
            })
        };
        self.rooms()
            .iter()
            .enumerate()
            .map(|(i, (folder, room))| {
                let main = i == 0;
                drive_dto(
                    main,
                    folder,
                    *room,
                    read_back[usize::from(!main)],
                    bytes_per_sec,
                    failed(main),
                )
            })
            .collect()
    }
}
