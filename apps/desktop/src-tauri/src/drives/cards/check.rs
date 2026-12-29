//! Is this card fit for work? Written, read back from the card itself, and deleted.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::Instant;

use rr_storage::{hash_file_while, StorageError, StreamHasher};
use serde::Serialize;

const BLOCK: usize = 1024 * 1024;
const FILE: &str = ".resonate-check.tmp";
/// When a card is put in.
pub const QUICK_MB: usize = 2;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Speed {
    pub write_mb_s: f64,
    pub read_mb_s: f64,
    pub megabytes: usize,
}

/// Bytes no drive can guess or squeeze, different for each block.
pub fn noise(block: u64, buf: &mut [u8]) {
    let mut s = block.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x517C_C1B7_2722_0A95;
    for word in buf.chunks_mut(8) {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        let bytes = s.to_le_bytes();
        word.copy_from_slice(&bytes[..word.len()]);
    }
}

/// `Ok(None)` = something more important came up.
pub fn check(
    card: &Path,
    megabytes: usize,
    go_on: &mut dyn FnMut() -> bool,
) -> Result<Option<Speed>, String> {
    let path = card.join(FILE);
    let done = write_and_read(&path, megabytes, go_on);
    let _ = fs::remove_file(&path);
    match done {
        Err(StorageError::Stopped) => Ok(None),
        Err(StorageError::ChecksumMismatch { .. }) => {
            Err("it does not give back what was written on it. Do not use this card".into())
        }
        Err(StorageError::Io(e)) => Err(words(&e)),
        Err(e) => Err(e.to_string()),
        Ok(speed) => Ok(Some(speed)),
    }
}

pub fn words(e: &std::io::Error) -> String {
    use std::io::ErrorKind::{PermissionDenied, ReadOnlyFilesystem, StorageFull};
    match e.kind() {
        PermissionDenied | ReadOnlyFilesystem => {
            "it cannot be written on. Is the lock on its side closed?".into()
        }
        StorageFull => "it is full".into(),
        // Windows: ERROR_WRITE_PROTECT
        _ if cfg!(windows) && e.raw_os_error() == Some(19) => {
            "it is write protected. Is the lock on its side closed?".into()
        }
        _ => e.to_string(),
    }
}

fn write_and_read(
    path: &Path,
    megabytes: usize,
    go_on: &mut dyn FnMut() -> bool,
) -> Result<Speed, StorageError> {
    let mut hasher = StreamHasher::new();
    let mut buf = vec![0u8; BLOCK];
    let begun = Instant::now();
    let mut file = File::create(path)?;
    for n in 0..megabytes {
        if !go_on() {
            return Err(StorageError::Stopped);
        }
        noise(n as u64, &mut buf);
        hasher.update(&buf);
        file.write_all(&buf)?;
    }
    file.sync_all()?;
    drop(file);
    let written = begun.elapsed().as_secs_f64();
    let want = hasher.finalize();
    let begun = Instant::now();
    let back = hash_file_while(path, go_on)?;
    let read = begun.elapsed().as_secs_f64();
    if back != want {
        return Err(StorageError::ChecksumMismatch {
            path: path.to_path_buf(),
            expected: want.sha256_hex,
            actual: back.sha256_hex,
        });
    }
    let rate = |secs: f64| (megabytes as f64 / secs.max(1e-6) * 10.0).round() / 10.0;
    Ok(Speed {
        write_mb_s: rate(written),
        read_mb_s: rate(read),
        megabytes,
    })
}
