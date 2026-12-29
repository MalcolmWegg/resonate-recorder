//! Copies of the songs and sample pads of PLAYBACK, so that they are there after a restart. The
//! page gets a dropped file without the place it came from, so the app keeps the file itself:
//! next to what the screens remember (`show_settings`), that is on this computer, or in STRICT
//! NDA mode on the recording drives. The list of them is one of the things the screens remember.
//!
//! The recording comes first. The page sends a song in small pieces, and none while a take
//! rolls: all at once it would keep the computer busy for many seconds.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD, Engine};
use tauri::{ipc::Response, State};

use crate::cart::commands::{lock_engine, SharedEngine};
use crate::system::show_settings;

const FOLDER: &str = "songs";
/// Read in one go. The page sends pieces of the same length.
const PIECE: usize = 384 * 1024;
/// Between two pieces read from the drive that is being recorded to.
const SLOWLY: Duration = Duration::from_millis(40);

/// The folder of the songs beside the settings in `config_dir`.
fn beside(config_dir: &Path) -> PathBuf {
    config_dir.join(FOLDER)
}

/// Only names the page makes up itself: no way out of the folder.
fn checked(name: &str) -> Result<&str, String> {
    let fine = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.';
    let ok = name.len() <= 80 && name.chars().all(fine) && !name.starts_with('.');
    let ok = ok && [".wav", ".mp3", ".flac"].iter().any(|e| name.ends_with(e));
    ok.then_some(name).ok_or_else(|| "not a song".to_owned())
}

/// While it is not complete.
fn part_of(song: &Path) -> PathBuf {
    song.with_extension("part")
}

/// Write one piece behind the `at` bytes that are there.
fn add(song: &Path, at: u64, piece: &[u8], last: bool) -> std::io::Result<()> {
    let part = part_of(song);
    if at == 0 {
        fs::create_dir_all(song.parent().unwrap_or(Path::new("")))?;
        File::create(&part)?;
    }
    let mut file = OpenOptions::new().append(true).open(&part)?;
    if file.metadata()?.len() != at {
        return Err(std::io::Error::other("a piece of the song is missing"));
    }
    file.write_all(piece)?;
    if last {
        file.sync_all()?;
        drop(file);
        fs::rename(&part, song)?;
    }
    Ok(())
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to.parent().unwrap_or(Path::new("")))?;
    let part = part_of(to);
    fs::copy(from, &part)?;
    // Windows does not do this for a file that is only read. It is still copied.
    let _ = File::open(&part).and_then(|f| f.sync_all());
    fs::rename(&part, to)
}

/// Keep one more piece of a song, in all `folders` once it is complete, main one first.
fn keep(folders: &[PathBuf], name: &str, at: u64, piece: &[u8], last: bool) -> Result<(), String> {
    let (main, backups) = folders.split_first().ok_or("its drive is not connected")?;
    let song = beside(main).join(name);
    if let Err(e) = add(&song, at, piece, last) {
        let _ = fs::remove_file(part_of(&song));
        return Err(format!("{}: {e}", song.display()));
    }
    for backup in backups.iter().filter(|_| last) {
        // The backup says elsewhere that it is away.
        let _ = copy(&song, &beside(backup).join(name));
    }
    Ok(())
}

#[tauri::command(async)]
pub fn keep_song(name: String, at: u64, piece: String, last: bool) -> Result<(), String> {
    let piece = STANDARD.decode(piece).map_err(|e| e.to_string())?;
    let folders = show_settings::config_dirs();
    keep(&folders, checked(&name)?, at, &piece, last)
}

/// The next piece of a song from `at` on. Empty: that was all.
fn read(folders: &[PathBuf], name: &str, at: u64) -> Result<Vec<u8>, String> {
    let found = folders
        .iter()
        .find_map(|dir| File::open(beside(dir).join(name)).ok());
    let mut file = found.ok_or("the file is gone")?;
    let mut piece = Vec::with_capacity(PIECE);
    file.seek(SeekFrom::Start(at))
        .and_then(|_| file.take(PIECE as u64).read_to_end(&mut piece))
        .map_err(|e| e.to_string())?;
    Ok(piece)
}

#[tauri::command(async)]
pub fn load_song(
    engine: State<'_, SharedEngine>,
    name: String,
    at: u64,
) -> Result<Response, String> {
    if lock_engine(&engine)?.is_recording() {
        std::thread::sleep(SLOWLY);
    }
    let piece = read(&show_settings::config_dirs(), checked(&name)?, at)?;
    Ok(Response::new(piece))
}

/// Away from the list: the copy goes. The file it came from is not touched.
#[tauri::command(async)]
pub fn forget_song(name: String) -> Result<(), String> {
    let name = checked(&name)?;
    for dir in show_settings::config_dirs() {
        let _ = fs::remove_file(beside(&dir).join(name));
    }
    Ok(())
}

/// STRICT NDA is turned on or off: all songs of one settings folder also into others.
pub fn copy_all(from: &Path, to: &[PathBuf]) -> Result<(), String> {
    let Ok(all) = fs::read_dir(beside(from)) else {
        return Ok(());
    };
    for song in all.flatten() {
        let name = song.file_name().to_string_lossy().into_owned();
        if checked(&name).is_err() {
            continue;
        }
        for (i, dir) in to.iter().enumerate() {
            let one = copy(&song.path(), &beside(dir).join(&name));
            if i == 0 {
                one.map_err(|e| format!("{name}: {e}"))?;
            }
        }
    }
    Ok(())
}

pub fn remove_all(config_dir: &Path) -> Result<(), String> {
    let folder = beside(config_dir);
    match fs::remove_dir_all(&folder) {
        Err(e) if folder.exists() => Err(format!("remove {}: {e}", folder.display())),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rr-songs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    #[test]
    fn a_name_cannot_leave_the_folder() {
        for good in ["cue-1766-ab3.wav", "pad-3-1766.flac", "a.b.mp3"] {
            assert!(checked(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            ".wav",
            "../x.wav",
            "a/b.wav",
            "a\\b.wav",
            "x.exe",
            "C:x.wav",
            "x.wav.part",
        ] {
            assert!(checked(bad).is_err(), "{bad}");
        }
    }

    fn send(to: &[PathBuf], name: &str, song: &[u8]) -> Result<(), String> {
        let mut at = 0;
        for piece in song.chunks(PIECE) {
            let last = at + piece.len() == song.len();
            keep(to, name, at as u64, piece, last)?;
            at += piece.len();
        }
        Ok(())
    }

    #[test]
    fn a_song_goes_along_when_the_show_moves_and_leaves_nothing_behind() {
        let (pc, main, backup) = (folder("pc"), folder("main"), folder("backup"));
        let song: Vec<u8> = (0..PIECE * 2 + 77).map(|i| (i % 251) as u8).collect();
        send(std::slice::from_ref(&pc), "a.wav", &song).expect("keep");
        fs::write(beside(&pc).join("b.part"), "cut off").expect("rest of a crash");
        copy_all(&pc, &[main.clone(), backup.clone()]).expect("move");
        for dir in [&main, &backup] {
            assert_eq!(fs::read(beside(dir).join("a.wav")).expect("there"), song);
            assert_eq!(fs::read_dir(beside(dir)).expect("dir").count(), 1);
        }
        let (mut back, drives) = (Vec::new(), [folder("empty"), main.clone()]);
        loop {
            let piece = read(&drives, "a.wav", back.len() as u64).expect("read");
            if piece.is_empty() {
                break;
            }
            back.extend(piece);
        }
        assert_eq!(back, song);
        assert!(read(&drives, "b.wav", 0).is_err());
        remove_all(&pc).expect("remove");
        assert!(!beside(&pc).exists());
        remove_all(&pc).expect("nothing there is fine");
        copy_all(&pc, &[main]).expect("no songs is fine");
    }

    #[test]
    fn a_song_with_a_piece_missing_never_becomes_one() {
        let dir = [folder("piece")];
        keep(&dir, "a.wav", 0, b"abc", false).expect("first");
        assert!(keep(&dir, "a.wav", 5, b"def", true).is_err());
        assert!(keep(&dir, "a.wav", 3, b"def", true).is_err(), "given up");
        assert_eq!(fs::read_dir(beside(&dir[0])).expect("dir").count(), 0);
    }

    #[test]
    fn a_main_drive_that_fails_is_told_a_backup_is_not() {
        let good = folder("good");
        // A file where the folder should be.
        let bad = good.join("file");
        fs::write(&bad, "x").expect("file");
        assert!(send(&[good.clone(), bad.clone()], "a.wav", b"x").is_ok());
        assert!(send(&[bad, good], "a.wav", b"x").is_err());
        assert!(send(&[], "a.wav", b"x").is_err());
    }
}
