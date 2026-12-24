//! On-the-fly XXH64 + SHA-256 streaming checksums and true read-back flash verification (Q38).

use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use xxhash_rust::xxh64::Xxh64;

use crate::error::{Result, StorageError};

/// Combined fast XXH64 + cryptographic SHA-256 file digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChecksums {
    pub xxh64_hex: String,
    pub sha256_hex: String,
    pub file_size_bytes: u64,
}

/// Incremental dual hasher fed during streaming writes (XXH64 + SHA-256).
pub struct StreamHasher {
    xxh: Xxh64,
    sha: Sha256,
    bytes: u64,
}

impl Default for StreamHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamHasher {
    pub fn new() -> Self {
        Self {
            xxh: Xxh64::new(0),
            sha: Sha256::new(),
            bytes: 0,
        }
    }

    /// Feed a chunk of bytes into both XXH64 and SHA-256 hashers.
    #[inline]
    pub fn update(&mut self, data: &[u8]) {
        self.xxh.update(data);
        self.sha.update(data);
        self.bytes = self.bytes.saturating_add(data.len() as u64);
    }

    /// Finalize into lowercase hexadecimal digests.
    pub fn finalize(self) -> FileChecksums {
        let xxh64_hex = format!("{:016x}", self.xxh.digest());
        let sha_bytes = self.sha.finalize();
        let sha256_hex = bytes_to_hex(&sha_bytes);
        FileChecksums {
            xxh64_hex,
            sha256_hex,
            file_size_bytes: self.bytes,
        }
    }
}

/// Read a file back and hash it (Q38). From the drive itself, not from what the system still has
/// in memory of it, wherever the system allows that.
pub fn hash_file_readback(path: &Path) -> Result<FileChecksums> {
    hash_file_while(path, &mut || true)
}

/// The same for long files: `go_on` is asked before every block. It may take its time (a take is
/// rolling and the drive has to be left alone) or say no, which ends in [`StorageError::Stopped`].
pub fn hash_file_while(path: &Path, go_on: &mut dyn FnMut() -> bool) -> Result<FileChecksums> {
    let mut hasher = StreamHasher::new();
    crate::read_back::read_from_drive(path, &mut |block| {
        hasher.update(block);
        go_on()
    })?;
    Ok(hasher.finalize())
}

/// Verify that `path` on disk matches `expected_sha256` byte-for-byte via true read-back.
pub fn verify_file_readback_sha256(path: &Path, expected_sha256: &str) -> Result<FileChecksums> {
    let actual = hash_file_readback(path)?;
    if !actual.sha256_hex.eq_ignore_ascii_case(expected_sha256) {
        return Err(StorageError::ChecksumMismatch {
            path: path.to_path_buf(),
            expected: expected_sha256.to_ascii_lowercase(),
            actual: actual.sha256_hex,
        });
    }
    Ok(actual)
}

/// Compare Primary and Backup files byte-for-byte via read-back SHA-256 + XXH64.
pub fn verify_mirror_pair(primary: &Path, backup: &Path) -> Result<FileChecksums> {
    let p_hash = hash_file_readback(primary)?;
    let b_hash = hash_file_readback(backup)?;
    if p_hash.sha256_hex != b_hash.sha256_hex || p_hash.xxh64_hex != b_hash.xxh64_hex {
        return Err(StorageError::ChecksumMismatch {
            path: backup.to_path_buf(),
            expected: p_hash.sha256_hex,
            actual: b_hash.sha256_hex,
        });
    }
    Ok(p_hash)
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}
