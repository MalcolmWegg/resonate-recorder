//! SD Card Recording, Insert Health Probe (Q40), Safe Removable exFAT Formatter (Q33),
//! 1-Tap Safe Eject for DIT (Q32), and Mid-Day Card Spanning (Q35).

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::checksum::{hash_file_readback, StreamHasher};
use crate::error::{Result, StorageError};
use crate::mhl::RollManifest;
use crate::volume_guid::DetectedVolume;

/// Q40 Insert Health Probe payload size (`2 MiB`).
pub const SD_PROBE_SIZE_BYTES: usize = 2 * 1024 * 1024;
/// Q33 Recommended exFAT allocation unit size for multi-track WAV recording (`128 KiB`).
pub const EXFAT_ALLOC_UNIT_BYTES: u32 = 128 * 1024;

/// Q31 Per-slot SD card write mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SdWriteMode {
    /// Live mirroring using 256 MiB RAM stall-absorber write-behind queue.
    LiveMirror256Mb,
    /// Post-take automatic copy + true read-back SHA-256 verification after `STOP`.
    #[default]
    PostTakeAutoCopy,
}

/// Q40 Result of the 2 MB write + read-back + delete SD insert health probe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SdProbeResult {
    pub path: PathBuf,
    pub passed: bool,
    pub write_mb_s: f64,
    pub read_mb_s: f64,
    pub sha256_verified: bool,
    pub failure_reason: Option<String>,
}

/// Execute the Q40 `2 MB` write + read-back SHA-256 + delete SD insert health probe.
///
/// Catches write-protect tabs, failing flash, and silent read-back corruption before rolling.
pub fn run_sd_insert_probe(mount_dir: &Path, probe_bytes: usize) -> SdProbeResult {
    let size = probe_bytes.max(64 * 1024);
    let probe_path = mount_dir.join(".rr-sd-insert-probe.bin");
    // Deterministic non-zero PRNG pattern so controllers cannot trivially deduplicate zeros
    let mut payload = vec![0u8; size];
    let mut state: u64 = 0x517C_C1B7_2722_0A95;
    for chunk in payload.as_chunks_mut::<8>().0 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        *chunk = state.to_le_bytes();
    }

    let mut expected_hasher = StreamHasher::new();
    expected_hasher.update(&payload);
    let expected = expected_hasher.finalize();

    let t_write = Instant::now();
    let write_res = (|| -> std::io::Result<()> {
        fs::create_dir_all(mount_dir)?;
        let mut f = File::create(&probe_path)?;
        f.write_all(&payload)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = fs::remove_file(&probe_path);
        return SdProbeResult {
            path: mount_dir.to_path_buf(),
            passed: false,
            write_mb_s: 0.0,
            read_mb_s: 0.0,
            sha256_verified: false,
            failure_reason: Some(format!("write failed (write-protected or offline): {e}")),
        };
    }
    let write_mb_s = (size as f64 / (1024.0 * 1024.0)) / t_write.elapsed().as_secs_f64().max(1e-6);

    let t_read = Instant::now();
    let read_res = hash_file_readback(&probe_path);
    let _ = fs::remove_file(&probe_path);

    match read_res {
        Ok(actual) => {
            let read_mb_s =
                (size as f64 / (1024.0 * 1024.0)) / t_read.elapsed().as_secs_f64().max(1e-6);
            let ok = actual.sha256_hex == expected.sha256_hex;
            SdProbeResult {
                path: mount_dir.to_path_buf(),
                passed: ok,
                write_mb_s,
                read_mb_s,
                sha256_verified: ok,
                failure_reason: (!ok)
                    .then(|| "SD read-back SHA-256 mismatch (corrupt flash)".into()),
            }
        }
        Err(e) => SdProbeResult {
            path: mount_dir.to_path_buf(),
            passed: false,
            write_mb_s,
            read_mb_s: 0.0,
            sha256_verified: false,
            failure_reason: Some(format!("read-back failed: {e}")),
        },
    }
}

/// Q33 Safe Removable Media Formatter guard: verifies target is removable, is NOT system/Primary,
/// and has an exact typed confirmation token matching its volume label before building format args.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafeFormatCommand {
    pub volume_path: PathBuf,
    pub volume_label: String,
    pub filesystem: String,
    pub allocation_unit_bytes: u32,
}

pub fn validate_safe_exfat_format(
    target: &DetectedVolume,
    primary_root: &Path,
    typed_confirmation: &str,
    new_label: &str,
) -> Result<SafeFormatCommand> {
    if !target.is_removable {
        return Err(StorageError::UnsafeFormatTarget {
            path: target.mount_path.clone(),
            reason: "target volume is NOT removable media".into(),
        });
    }
    let path_str = target.mount_path.to_string_lossy();
    if path_str == "/"
        || path_str.eq_ignore_ascii_case("C:\\")
        || path_str.eq_ignore_ascii_case("C:")
    {
        return Err(StorageError::UnsafeFormatTarget {
            path: target.mount_path.clone(),
            reason: "cannot format OS system volume".into(),
        });
    }
    if primary_root.starts_with(&target.mount_path) || target.mount_path.starts_with(primary_root) {
        return Err(StorageError::UnsafeFormatTarget {
            path: target.mount_path.clone(),
            reason: "cannot format active Primary recording drive".into(),
        });
    }
    let expected_token = format!("FORMAT {}", target.volume_label);
    if typed_confirmation.trim() != expected_token {
        return Err(StorageError::UnsafeFormatTarget {
            path: target.mount_path.clone(),
            reason: format!("typed confirmation must match '{expected_token}'"),
        });
    }
    Ok(SafeFormatCommand {
        volume_path: target.mount_path.clone(),
        volume_label: rr_bwf::sanitize_component(new_label),
        filesystem: "exFAT".into(),
        allocation_unit_bytes: EXFAT_ALLOC_UNIT_BYTES,
    })
}

/// Q32/Q35 Safe Eject & Card-Spanning handoff state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafeEjectReceipt {
    pub card_path: PathBuf,
    pub roll_name: String,
    pub mhl_path: PathBuf,
    pub sha256_path: PathBuf,
    pub files_verified: usize,
    pub safe_to_remove: bool,
}

/// Finalize Roll manifests, verify every file on the SD card via true read-back SHA-256 (Q38),
/// and issue a `SafeEjectReceipt` ready for DIT handoff (Q32/Q35).
pub fn prepare_safe_eject_for_dit(
    card_root: &Path,
    manifest: &RollManifest,
) -> Result<SafeEjectReceipt> {
    let (mhl_path, sha256_path) = manifest.write_to_dir(card_root)?;
    let files_verified = manifest.verify_against_dir(card_root)?;
    Ok(SafeEjectReceipt {
        card_path: card_root.to_path_buf(),
        roll_name: manifest.roll_name.clone(),
        mhl_path,
        sha256_path,
        files_verified,
        safe_to_remove: true,
    })
}
