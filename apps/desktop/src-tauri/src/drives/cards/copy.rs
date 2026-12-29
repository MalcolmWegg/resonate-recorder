//! One take onto one card.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use rr_bwf::extended_windows_path;
use rr_storage::{copy_checked, FileChecksums, StorageError};

use super::book::Entry;
use super::check::words;
use crate::cart::types::TakeDto;
use crate::drives::roll_delivery::KnownFiles;

/// A copy is made here first, and gets its name when it has been read back.
pub const INCOMING: &str = ".resonate-incoming";
/// Left free on a card: room for reports and lists.
pub const SPARE: u64 = 256 * 1024 * 1024;
/// FAT32 cannot hold a longer file.
const FAT32_LONGEST: u64 = u32::MAX as u64;

#[derive(Debug, PartialEq, Eq)]
pub enum Failed {
    /// Something more important came up.
    Stopped,
    /// It needs another card.
    Full,
    /// This take cannot go onto a card like this one. The others can.
    Take(String),
    /// The card does not work.
    Card(String),
}

pub struct Job {
    pub from: PathBuf,
    pub want: Entry,
    pub size: u64,
}

/// What should be on the card for this take. `None` = not yet: it has not been read back from
/// the main drive, an edit is on its way into its file, or its file is not there.
/// `folders`: the recording folders. If the main drive has failed, the take is on the backup.
pub fn job_for(take: &TakeDto, folders: &[PathBuf]) -> Option<Job> {
    if take.edit_owed || take.moving.is_some() {
        return None;
    }
    let from = PathBuf::from(take.file_path.as_deref()?);
    let below = folders.iter().find_map(|f| from.strip_prefix(f).ok())?;
    let names: Vec<_> = below
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let want = Entry {
        file: names.join("/"),
        sha256: take.sha256.clone()?,
    };
    let size = from.metadata().ok().filter(|m| m.is_file())?.len();
    Some(Job { from, want, size })
}

pub fn on(card: &Path, file: &str) -> PathBuf {
    file.split('/').fold(card.to_path_buf(), |at, n| at.join(n))
}

impl Job {
    /// `None` = it fits.
    pub fn room(&self, free: u64, total: u64, file_system: &str) -> Option<Failed> {
        let fat32 = ["FAT32", "VFAT"].contains(&file_system.to_ascii_uppercase().as_str());
        if fat32 && self.size > FAT32_LONGEST {
            return Some(Failed::Take(
                "it is longer than 4 GB, which a FAT32 card cannot hold. Format the card as exFAT"
                    .into(),
            ));
        }
        if self.size.saturating_add(SPARE) > total {
            return Some(Failed::Take(
                "it is too big for this card, even an empty one. It is on the recording drives only"
                    .into(),
            ));
        }
        (self.size.saturating_add(SPARE) > free).then_some(Failed::Full)
    }

    /// `was`: what this take left on the card before it was changed.
    pub fn run(
        &self,
        card: &Path,
        was: Option<&Entry>,
        known: &mut KnownFiles,
        go_on: &mut dyn FnMut() -> bool,
    ) -> Result<FileChecksums, Failed> {
        let to = on(card, &self.want.file);
        let want = self.want.sha256.as_str();
        if to.is_file() {
            let there = known.read(&to, go_on).map(|c| c.sha256_hex);
            match there {
                Err(StorageError::Stopped) => return Err(Failed::Stopped),
                Ok(sha) if sha.eq_ignore_ascii_case(want) => {
                    self.clear_away(card, was, known, go_on);
                    return known.read(&to, go_on).map_err(|e| self.why(e));
                }
                // Ours, and out of date: the new one takes its place below.
                Ok(sha) if was.is_some_and(|w| w.file == self.want.file && w.sha256 == sha) => {}
                _ => {
                    let why = "another file with its name is on this card and was left alone";
                    return Err(Failed::Take(why.into()));
                }
            }
        }
        let name = to.file_name().unwrap_or_default();
        let incoming = card.join(INCOMING);
        let tmp = incoming.join(name);
        // Left from a copy that was made while the take rolled. It counts only if it is the same.
        let left = tmp.is_file().then(|| known.read(&tmp, go_on));
        match left {
            Some(Err(StorageError::Stopped)) => return Err(Failed::Stopped),
            Some(Ok(sums)) if sums.sha256_hex.eq_ignore_ascii_case(want) => {}
            Some(_) => fs::remove_file(&tmp).map_err(|e| self.why(e.into()))?,
            None => {}
        }
        let copied = copy_checked(&self.from, &tmp, card, Some(want), go_on);
        let sums = copied.map_err(|e| self.why(e))?.checksums().clone();
        let place = || -> std::io::Result<()> {
            if let Some(dir) = to.parent() {
                fs::create_dir_all(extended_windows_path(dir))?;
            }
            fs::rename(extended_windows_path(&tmp), extended_windows_path(&to))
        };
        place().map_err(|e| self.why(e.into()))?;
        let _ = fs::remove_dir(&incoming);
        known.remember(&to, &sums);
        self.clear_away(card, was, known, go_on);
        Ok(sums)
    }

    /// The take has another name now. The file with the old one goes, if it is still what the app
    /// put there; the new one has been read back by now.
    fn clear_away(
        &self,
        card: &Path,
        was: Option<&Entry>,
        known: &mut KnownFiles,
        go_on: &mut dyn FnMut() -> bool,
    ) {
        let Some(was) = was.filter(|w| w.file != self.want.file) else {
            return;
        };
        let old = on(card, &was.file);
        let ours = known.read(&old, go_on);
        if ours.is_ok_and(|c| c.sha256_hex == was.sha256) {
            let _ = fs::remove_file(&old);
        }
    }

    fn why(&self, e: StorageError) -> Failed {
        match e {
            StorageError::Stopped => Failed::Stopped,
            StorageError::ChecksumMismatch { path, .. } if path == self.from => {
                Failed::Take("the file on the main drive is not what was recorded".into())
            }
            StorageError::ChecksumMismatch { .. } => Failed::Card(
                "it does not give back what was written on it. Do not use this card".into(),
            ),
            StorageError::Io(e) if e.kind() == ErrorKind::StorageFull => Failed::Full,
            // Is it the main drive that does not answer? Then the card is not to blame.
            StorageError::Io(e) if !self.from.is_file() => {
                Failed::Take(format!("it cannot be read from the main drive: {e}"))
            }
            StorageError::Io(e) => Failed::Card(words(&e)),
            e => Failed::Take(e.to_string()),
        }
    }
}
