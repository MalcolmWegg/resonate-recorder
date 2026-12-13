//! Q24 Volume-GUID + Volume-Label drive binding (survives Windows drive-letter swaps and
//! detects wrong media mounted on a previously configured drive letter).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Result, StorageError};

/// Persistent binding for a Primary, Backup, or 3rd Mirror drive (Q24).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeBinding {
    /// Logical role name (`"Primary"`, `"Backup"`, `"Mirror3"`).
    pub role: String,
    /// Windows Volume GUID (`\\?\Volume{...}\`) or Unix device/UUID identifier.
    pub volume_guid: String,
    /// Human-readable volume label (e.g., `"RESONATE_NVME"`, `"DIT_SD_01"`).
    pub volume_label: String,
    /// Last known mount path (`D:\Shoots` or `/mnt/primary`).
    pub mount_path: PathBuf,
    /// True if removable media (SD card / USB drive eligible for Q33 Safe Formatter).
    pub is_removable: bool,
}

/// Live volume identity detected on a mounted path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedVolume {
    pub volume_guid: String,
    pub volume_label: String,
    pub mount_path: PathBuf,
    pub filesystem: String,
    pub is_removable: bool,
}

/// Verify that `detected` matches `binding` by Volume GUID (primary key), returning a loud
/// `VolumeMismatch` error if a different drive appeared on the same letter (Q24).
pub fn verify_volume_binding(binding: &VolumeBinding, detected: &DetectedVolume) -> Result<()> {
    if !binding
        .volume_guid
        .eq_ignore_ascii_case(&detected.volume_guid)
    {
        return Err(StorageError::VolumeMismatch {
            expected_guid: binding.volume_guid.clone(),
            actual_guid: detected.volume_guid.clone(),
        });
    }
    Ok(())
}

/// Locate a bound volume across a list of currently mounted volumes even if its drive letter changed.
pub fn resolve_bound_volume<'a>(
    binding: &VolumeBinding,
    mounted: &'a [DetectedVolume],
) -> Option<&'a DetectedVolume> {
    mounted
        .iter()
        .find(|v| v.volume_guid.eq_ignore_ascii_case(&binding.volume_guid))
}

/// Inspect the volume backing `path` (best-effort cross-platform metadata).
pub fn inspect_path_volume(path: &Path) -> DetectedVolume {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let dev = std::fs::metadata(path).map(|m| m.dev()).unwrap_or(0);
        let label = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("root")
            .to_string();
        DetectedVolume {
            volume_guid: format!("unix-dev-{dev}"),
            volume_label: label,
            mount_path: path.to_path_buf(),
            filesystem: "ext4".into(),
            is_removable: false,
        }
    }
    #[cfg(windows)]
    {
        let root = path
            .components()
            .next()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .unwrap_or_else(|| "C:\\".into());
        DetectedVolume {
            volume_guid: format!("\\\\?\\Volume{{win-{root}}}\\"),
            volume_label: root,
            mount_path: path.to_path_buf(),
            filesystem: "NTFS".into(),
            is_removable: false,
        }
    }
}
