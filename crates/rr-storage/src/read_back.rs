//! Reading a file from the drive and not from the system's memory of it. What was just written
//! would otherwise be compared with itself, and a card that lost it would pass.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::error::{Result, StorageError};

/// A multiple of every sector size in use.
const ALIGN: usize = 4096;
const BLOCK: usize = 1024 * 1024;

/// Hand the file over block by block, until `take` returns `false`.
pub(crate) fn read_from_drive(path: &Path, take: &mut dyn FnMut(&[u8]) -> bool) -> Result<u64> {
    let direct = match open_direct(path) {
        Ok(file) => read_all(file, path, cfg!(windows), take),
        // Not every file system can do it (network drives, some card readers).
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(e.into()),
        Err(_) => None,
    };
    match direct {
        Some(done) => done,
        None => read_all(File::open(path)?, path, false, take)
            .unwrap_or_else(|| Err(io::Error::other("the drive cannot be read").into())),
    }
}

/// `None` = the drive refused before a single block was read.
/// `whole_sectors`: the file was opened so that every read has to begin on a sector.
fn read_all(
    mut file: File,
    path: &Path,
    mut whole_sectors: bool,
    take: &mut dyn FnMut(&[u8]) -> bool,
) -> Option<Result<u64>> {
    let mut room = vec![0u8; BLOCK + ALIGN];
    let at = room.as_ptr().align_offset(ALIGN).min(ALIGN);
    let buf = &mut room[at..at + BLOCK];
    let mut total = 0u64;
    loop {
        let n = match file.read(buf) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) if total == 0 => return None,
            Err(e) => return Some(Err(e.into())),
        };
        if n > 0 && !take(&buf[..n]) {
            return Some(Err(StorageError::Stopped));
        }
        total += n as u64;
        if n == 0 {
            break;
        }
        // Behind an odd number of bytes comes the end, as a rule. If not, go on the usual way.
        if whole_sectors && !n.is_multiple_of(ALIGN) {
            whole_sectors = false;
            match File::open(path).and_then(|mut f| f.seek(SeekFrom::Start(total)).map(|_| f)) {
                Ok(rest) => file = rest,
                Err(e) => return Some(Err(e.into())),
            }
        }
    }
    match file.metadata() {
        Ok(m) if m.len() > total => Some(Err(io::Error::from(io::ErrorKind::UnexpectedEof).into())),
        _ => Some(Ok(total)),
    }
}

#[cfg(windows)]
fn open_direct(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
    const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_SEQUENTIAL_SCAN)
        .open(path)
}

/// Linux: tell the system to forget the file, then read it as usual.
#[cfg(target_os = "linux")]
fn open_direct(path: &Path) -> io::Result<File> {
    use std::os::fd::AsRawFd;
    extern "C" {
        fn posix_fadvise64(fd: i32, offset: i64, len: i64, advice: i32) -> i32;
    }
    const POSIX_FADV_DONTNEED: i32 = 4;
    let file = File::open(path)?;
    // Only what is on the drive already can be forgotten.
    let _ = file.sync_data();
    // SAFETY: a plain call on an open file; it changes nothing but the cache.
    unsafe { posix_fadvise64(file.as_raw_fd(), 0, 0, POSIX_FADV_DONTNEED) };
    Ok(file)
}

#[cfg(target_os = "macos")]
fn open_direct(path: &Path) -> io::Result<File> {
    use std::os::fd::AsRawFd;
    extern "C" {
        fn fcntl(fd: i32, cmd: i32, ...) -> i32;
    }
    const F_NOCACHE: i32 = 48;
    let file = File::open(path)?;
    // SAFETY: a plain call on an open file; it changes nothing but the cache.
    unsafe { fcntl(file.as_raw_fd(), F_NOCACHE, 1) };
    Ok(file)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn open_direct(path: &Path) -> io::Result<File> {
    File::open(path)
}

#[cfg(test)]
mod read_back_tests {
    use super::*;

    #[test]
    fn every_length_comes_back_whole() {
        let dir = std::env::temp_dir().join(format!("rr-readback-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.bin");
        for len in [
            0,
            1,
            511,
            4096,
            4097,
            BLOCK - 1,
            BLOCK,
            BLOCK + 1,
            2 * BLOCK + 4096,
        ] {
            let want: Vec<u8> = (0..len).map(|i| (i * 7 % 251) as u8).collect();
            std::fs::write(&path, &want).unwrap();
            let mut got = Vec::new();
            let n = read_from_drive(&path, &mut |b| {
                got.extend_from_slice(b);
                true
            })
            .unwrap();
            assert_eq!(n, len as u64);
            assert!(got == want, "{len} bytes");
        }
        let mut blocks = 0;
        let stopped = read_from_drive(&path, &mut |_| {
            blocks += 1;
            false
        });
        assert!(matches!(stopped, Err(StorageError::Stopped)) && blocks == 1);
        assert!(read_from_drive(&dir.join("none"), &mut |_| true).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
