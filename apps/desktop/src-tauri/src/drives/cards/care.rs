//! Formatting a card, and finding out how fast it is and whether it is as big as it says.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use rr_storage::{hash_file_while, StorageError, StreamHasher};

use super::check::{noise, words};
use super::Found;
use crate::drives::roll_delivery::{can_eject, format_card, mount_of, volume_of};

const BLOCK: usize = 1024 * 1024;
/// In files of this size: a FAT32 card has a limit.
const FILE_MB: u64 = 1024;
const LEFT_FREE: u64 = 16 * 1024 * 1024;
const LONGEST_NAME: usize = 11;

/// What has to be typed before a card is formatted.
pub fn password(label: &str) -> String {
    format!("FORMAT {label}").trim().to_owned()
}

/// A name every system takes.
pub fn clean_name(name: &str) -> String {
    let ok = |c: &char| c.is_ascii_alphanumeric() || *c == '_' || *c == '-';
    let name = name.trim().replace(' ', "_").to_ascii_uppercase();
    name.chars().filter(ok).take(LONGEST_NAME).collect()
}

/// `used`: folders on drives that are never formatted. Everything is asked again here, right
/// before it happens: the card may have been changed since it was shown.
pub fn may_format(card: &Found, typed: &str, used: &[PathBuf]) -> Result<(), String> {
    let v = &card.volume;
    if typed.trim() != password(&v.label) {
        return Err(format!("type {} to format this card", password(&v.label)));
    }
    if volume_of(&v.at).as_ref().map(|now| &now.id) != Some(&v.id) {
        return Err("another card is in its place now".into());
    }
    can_eject(&v.at)?;
    let own = std::env::current_exe().ok();
    let mut never = used.iter().chain(own.iter());
    if never.any(|f| f.starts_with(&v.at) || mount_of(f).is_some_and(|m| m == v.at)) {
        return Err("this drive is used by the recorder".into());
    }
    Ok(())
}

pub fn format(card: &Found, name: &str) -> Result<(), String> {
    format_card(&card.volume.at, &clean_name(name))
}

fn is_empty(card: &Path) -> std::io::Result<bool> {
    let own = ["System Volume Information", "$RECYCLE.BIN", "LOST.DIR"];
    for f in fs::read_dir(card)? {
        let name = f?.file_name().to_string_lossy().into_owned();
        if !name.starts_with('.') && !own.contains(&&*name) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Fill the card, then read all of it back. A card that says it is bigger than it is loses what
/// was written first, so nothing is read before everything is written.
/// Returns the megabytes that were good. `Ok(None)` = stopped.
pub fn full_test(
    card: &Path,
    tell: &dyn Fn(String),
    go_on: &mut dyn FnMut() -> bool,
) -> Result<Option<u64>, String> {
    if !is_empty(card).map_err(|e| words(&e))? {
        return Err("only an empty card can be tested. Format it first".into());
    }
    let (free, _) = rr_storage::query_disk_space(card).map_err(|e| e.to_string())?;
    let all = free.saturating_sub(LEFT_FREE) / BLOCK as u64;
    let done = fill_and_read(card, all, tell, go_on);
    for n in 0..=all / FILE_MB {
        let _ = fs::remove_file(name(card, n));
    }
    done
}

fn name(card: &Path, n: u64) -> PathBuf {
    card.join(format!(".resonate-test-{n}.tmp"))
}

fn fill_and_read(
    card: &Path,
    all: u64,
    tell: &dyn Fn(String),
    go_on: &mut dyn FnMut() -> bool,
) -> Result<Option<u64>, String> {
    let percent = |mb: u64| mb * 100 / all.max(1);
    let mut files = Vec::new();
    let mut buf = vec![0u8; BLOCK];
    let mut mb = 0;
    while mb < all {
        let path = name(card, files.len() as u64);
        let mut file = File::create(&path).map_err(|e| words(&e))?;
        let mut hasher = StreamHasher::new();
        let begun = mb;
        while mb < all && mb - begun < FILE_MB {
            if !go_on() {
                return Ok(None);
            }
            noise(mb, &mut buf);
            hasher.update(&buf);
            let wrote = file.write_all(&buf);
            wrote.map_err(|e| format!("after {mb} MB: {}", words(&e)))?;
            mb += 1;
            if mb % 32 == 0 {
                file.sync_data().map_err(|e| words(&e))?;
                tell(format!("Full test: written {}%", percent(mb)));
            }
        }
        file.sync_all().map_err(|e| words(&e))?;
        files.push((path, hasher.finalize(), mb));
    }
    let (mut good, mut read) = (0, 0);
    for (path, want, until) in files {
        let back = hash_file_while(&path, &mut || {
            read += 1;
            if read % 32 == 0 {
                tell(format!("Full test: read back {}%", percent(read)));
            }
            go_on()
        });
        match back {
            Ok(sums) if sums == want => good = until,
            Err(StorageError::Stopped) => return Ok(None),
            Ok(_) | Err(_) => {
                return Err(format!(
                    "IT DOES NOT KEEP WHAT IS WRITTEN ON IT: only the first {good} of {all} MB came back right. Do not use this card"
                ))
            }
        }
    }
    Ok(Some(good))
}
