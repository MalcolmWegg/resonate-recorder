//! Q63 Cloud Auto-Upload: local sync folder target (Dropbox / Google Drive / OneDrive) AND
//! optional built-in `rclone` background uploader with bandwidth cap & roll-time pause/throttle.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::error::{Result, StorageError};
use crate::mirror::copy_and_verify;

/// Q63 Cloud upload destination mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CloudTarget {
    /// Zero-config local desktop sync folder (Dropbox / Google Drive / OneDrive).
    LocalSyncFolder { folder: PathBuf },
    /// Built-in `rclone` remote (e.g., `"gdrive:Productions/MyFilm"` or `"s3:bucket/roll"`).
    RcloneRemote {
        remote_spec: String,
        rclone_binary: PathBuf,
    },
}

/// Configuration for cloud post-take auto-upload (Q63).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudUploadConfig {
    pub enabled: bool,
    pub target: CloudTarget,
    /// Optional bandwidth cap in KiB/s (`0` = unlimited).
    pub bandwidth_limit_kib_s: u32,
    /// Automatically pause or throttle uploads while recording is active (Q36 / Q63).
    pub pause_while_rolling: bool,
    /// Reduced bandwidth cap in KiB/s if not paused during rolling.
    pub rolling_throttle_kib_s: u32,
}

/// Live UI badge state (`CLOUD: N/M UPLOADED ✓`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CloudUploadStatus {
    pub total_queued: usize,
    pub uploaded_count: usize,
    pub failed_count: usize,
    pub paused_for_recording: bool,
    pub last_error: Option<String>,
}

impl CloudUploadStatus {
    pub fn badge_text(&self) -> String {
        if self.paused_for_recording {
            format!(
                "CLOUD: {}/{} (PAUSED — REC)",
                self.uploaded_count, self.total_queued
            )
        } else if self.failed_count > 0 {
            format!(
                "CLOUD: {}/{} ({} FAILED)",
                self.uploaded_count, self.total_queued, self.failed_count
            )
        } else {
            format!(
                "CLOUD: {}/{} UPLOADED ✓",
                self.uploaded_count, self.total_queued
            )
        }
    }
}

/// Build deterministic `rclone copyto` CLI arguments (resumable, bandwidth-capped, checksummed).
pub fn build_rclone_args(
    src_file: &Path,
    remote_spec: &str,
    relative_dest: &Path,
    bw_limit_kib_s: u32,
) -> Vec<String> {
    let dest = format!(
        "{}/{}",
        remote_spec.trim_end_matches('/'),
        relative_dest.to_string_lossy().replace('\\', "/")
    );
    let mut args = vec![
        "copyto".into(),
        src_file.to_string_lossy().to_string(),
        dest,
        "--checksum".into(),
        "--retries".into(),
        "3".into(),
    ];
    if bw_limit_kib_s > 0 {
        args.push("--bwlimit".into());
        args.push(format!("{bw_limit_kib_s}K"));
    }
    args
}

/// Manage a post-take cloud upload queue honoring Q63 rolling-pause and bandwidth limits.
#[derive(Debug, Clone)]
pub struct CloudUploadQueue {
    config: CloudUploadConfig,
    pending: Vec<(PathBuf, PathBuf)>,
    status: CloudUploadStatus,
}

impl CloudUploadQueue {
    pub fn new(config: CloudUploadConfig) -> Self {
        Self {
            config,
            pending: Vec::new(),
            status: CloudUploadStatus::default(),
        }
    }

    pub fn enqueue(&mut self, src_file: PathBuf, relative_dest: PathBuf) {
        self.pending.push((src_file, relative_dest));
        self.status.total_queued += 1;
    }

    pub fn status(&self) -> &CloudUploadStatus {
        &self.status
    }

    /// Process next pending file if permitted (`is_recording` honors Q63 `pause_while_rolling`).
    pub fn step(&mut self, is_recording: bool) -> Result<bool> {
        if !self.config.enabled || self.pending.is_empty() {
            self.status.paused_for_recording = false;
            return Ok(false);
        }
        if is_recording && self.config.pause_while_rolling {
            self.status.paused_for_recording = true;
            return Ok(false);
        }
        self.status.paused_for_recording = false;

        let (src, rel) = self.pending.remove(0);
        let bw = if is_recording {
            self.config.rolling_throttle_kib_s
        } else {
            self.config.bandwidth_limit_kib_s
        };

        let res = match &self.config.target {
            CloudTarget::LocalSyncFolder { folder } => copy_and_verify(&src, &folder.join(&rel)),
            CloudTarget::RcloneRemote {
                remote_spec,
                rclone_binary,
            } => {
                let args = build_rclone_args(&src, remote_spec, &rel, bw);
                let out = Command::new(rclone_binary).args(&args).output()?;
                if out.status.success() {
                    Ok(())
                } else {
                    Err(StorageError::InvalidConfig(format!(
                        "rclone exited with {}: {}",
                        out.status,
                        String::from_utf8_lossy(&out.stderr)
                    )))
                }
            }
        };

        match res {
            Ok(()) => {
                self.status.uploaded_count += 1;
                Ok(true)
            }
            Err(e) => {
                self.status.failed_count += 1;
                self.status.last_error = Some(e.to_string());
                Err(e)
            }
        }
    }
}
