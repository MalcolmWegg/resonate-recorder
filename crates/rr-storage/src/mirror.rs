//! Multi-drive Mirroring Coordinator: Primary + Backup + optional 3rd asynchronous full mirror
//! (`docs/MIXER_JUDGMENT.md` §2, Q4, Q23, Q34, Q36, Q37).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rr_bwf::{retag_file, RetagMode, RetagUpdate, WriterConfig};
use serde::{Deserialize, Serialize};

use crate::checksum::verify_mirror_pair;
use crate::error::Result;
use crate::mhl::{MhlEntry, RollManifest};
use crate::writer_thread::{
    AutoSplitMode, DriveFaultInjection, DriveTakeReport, DriveWriterConfig, DriveWriterHandle,
    DEFAULT_QUEUE_BYTES,
};

/// Mirroring failure policy (`SPEC.md` §2.2.4, `MIXER_JUDGMENT.md` §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MirrorPolicy {
    /// Default on-set policy: Backup failure alerts loudly but NEVER interrupts Primary recording.
    #[default]
    Lenient,
    /// Strict policy: any failure on Primary OR Backup halts recording with error.
    Strict,
}

/// Configuration for a mirrored recording take across Primary + optional Backup + optional 3rd Mirror.
#[derive(Debug, Clone)]
pub struct MirrorSessionConfig {
    pub primary_root: PathBuf,
    pub backup_root: Option<PathBuf>,
    /// Q23/Q34: Optional 3rd asynchronous post-take full mirror destination.
    pub third_mirror_root: Option<PathBuf>,
    /// Relative take path under each root (e.g. `MyFilm/S001/12A_T01.WAV`).
    pub relative_take_path: PathBuf,
    pub roll_name: String,
    pub bwf_config: WriterConfig,
    pub policy: MirrorPolicy,
    pub queue_capacity_bytes: usize,
    pub auto_split: AutoSplitMode,
    pub primary_fault: DriveFaultInjection,
    pub backup_fault: DriveFaultInjection,
}

impl MirrorSessionConfig {
    pub fn new(
        primary_root: PathBuf,
        backup_root: Option<PathBuf>,
        relative_take_path: PathBuf,
        roll_name: impl Into<String>,
        bwf_config: WriterConfig,
    ) -> Self {
        Self {
            primary_root,
            backup_root,
            third_mirror_root: None,
            relative_take_path,
            roll_name: roll_name.into(),
            bwf_config,
            policy: MirrorPolicy::Lenient,
            queue_capacity_bytes: DEFAULT_QUEUE_BYTES,
            auto_split: AutoSplitMode::Off,
            primary_fault: DriveFaultInjection::None,
            backup_fault: DriveFaultInjection::None,
        }
    }
}

/// Live non-blocking dual-drive mirror session.
pub struct MirrorSession {
    cfg: MirrorSessionConfig,
    primary: DriveWriterHandle,
    backup: Option<DriveWriterHandle>,
    backup_alert_logged: bool,
}

/// Final verified result returned after stopping a [`MirrorSession`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MirrorTakeSummary {
    pub primary: DriveTakeReport,
    pub backup: Option<DriveTakeReport>,
    pub primary_backup_verified: bool,
    pub backup_needs_catchup: bool,
    pub third_mirror_copied: usize,
    pub alerts: Vec<String>,
}

impl MirrorSession {
    /// Open Primary (and Backup, if configured) writer threads and begin accepting audio blocks.
    pub fn start(cfg: MirrorSessionConfig) -> Result<Self> {
        let primary_path = cfg.primary_root.join(&cfg.relative_take_path);
        let primary = DriveWriterHandle::spawn(DriveWriterConfig {
            drive_label: "Primary".into(),
            path: primary_path,
            bwf_config: cfg.bwf_config.clone(),
            queue_capacity_bytes: cfg.queue_capacity_bytes,
            auto_split: cfg.auto_split,
            fault_injection: cfg.primary_fault,
        })?;

        let backup = if let Some(b_root) = &cfg.backup_root {
            let b_path = b_root.join(&cfg.relative_take_path);
            match DriveWriterHandle::spawn(DriveWriterConfig {
                drive_label: "Backup".into(),
                path: b_path,
                bwf_config: cfg.bwf_config.clone(),
                queue_capacity_bytes: cfg.queue_capacity_bytes,
                auto_split: cfg.auto_split,
                fault_injection: cfg.backup_fault,
            }) {
                Ok(h) => Some(h),
                Err(e) => {
                    if cfg.policy == MirrorPolicy::Strict {
                        let _ = primary.finalize();
                        return Err(e);
                    }
                    None
                }
            }
        } else {
            None
        };

        Ok(Self {
            cfg,
            primary,
            backup,
            backup_alert_logged: false,
        })
    }

    /// Dispatch one interleaved `f32` audio block to Primary and Backup writers.
    ///
    /// In `Lenient` mode (default), a Backup failure returns `Ok(Some(alert))` and Primary
    /// continues rolling with zero interruption (`MIXER_JUDGMENT.md` §2).
    pub fn write_block(&mut self, samples: &[f32]) -> Result<Option<String>> {
        let shared: Arc<[f32]> = Arc::from(samples);
        self.primary.enqueue_samples(Arc::clone(&shared))?;

        if let Some(backup) = &self.backup {
            if let Err(err) = backup.enqueue_samples(shared) {
                if self.cfg.policy == MirrorPolicy::Strict {
                    return Err(err);
                }
                if !self.backup_alert_logged {
                    self.backup_alert_logged = true;
                    return Ok(Some(format!(
                        "BACKUP DRIVE FAILED — continuing on Primary only ({err})"
                    )));
                }
            } else if !backup.is_healthy() && !self.backup_alert_logged {
                self.backup_alert_logged = true;
                let detail = backup
                    .failure_info()
                    .map(|(s, m)| format!("sample {s}: {m}"))
                    .unwrap_or_else(|| "write failure".into());
                return Ok(Some(format!(
                    "BACKUP DRIVE FAILED — continuing on Primary only ({detail})"
                )));
            }
        }
        Ok(None)
    }

    /// Trigger an immediate seamless `_PART2` rollover on active drives.
    pub fn request_split(&self) {
        self.primary.request_split();
        if let Some(b) = &self.backup {
            b.request_split();
        }
    }

    /// Force an immediate header flush + `fsync` across active drives.
    pub fn request_flush_header(&self) {
        self.primary.request_flush_header();
        if let Some(b) = &self.backup {
            b.request_flush_header();
        }
    }

    pub fn primary_handle(&self) -> &DriveWriterHandle {
        &self.primary
    }

    pub fn backup_handle(&self) -> Option<&DriveWriterHandle> {
        self.backup.as_ref()
    }

    /// Finalize Primary & Backup, verify `Primary == Backup` SHA-256, emit `.mhl`/`.sha256`
    /// manifests, and optionally copy completed parts to the 3rd async mirror (Q23/Q34).
    pub fn finalize(self) -> Result<MirrorTakeSummary> {
        let mut alerts = Vec::new();
        // Both drives at once: reading a long take back takes as long as writing it did.
        if let Some(b) = &self.backup {
            b.begin_finalize();
        }
        let primary = self.primary.finalize()?;
        let backup = match self.backup {
            Some(b) => Some(b.finalize()?),
            None => None,
        };

        let mut verified = false;
        let mut needs_catchup = false;

        if let Some(b_rep) = &backup {
            if b_rep.failed_at_sample.is_some() || b_rep.parts.len() != primary.parts.len() {
                needs_catchup = true;
                if let Some(pos) = b_rep.failed_at_sample {
                    alerts.push(format!(
                        "Backup failed at sample {pos}: {}",
                        b_rep.failure_reason.as_deref().unwrap_or("I/O error")
                    ));
                }
            } else {
                let mut all_ok = true;
                for (pp, bp) in primary.parts.iter().zip(b_rep.parts.iter()) {
                    if pp.checksums.sha256_hex != bp.checksums.sha256_hex
                        || pp.checksums.xxh64_hex != bp.checksums.xxh64_hex
                    {
                        all_ok = false;
                        needs_catchup = true;
                        alerts.push(format!(
                            "Primary/Backup checksum mismatch on part {}: {} != {}",
                            pp.part_number, pp.checksums.sha256_hex, bp.checksums.sha256_hex
                        ));
                    }
                }
                verified = all_ok;
            }
        } else if self.cfg.backup_root.is_some() {
            needs_catchup = true;
        }

        // Write per-Roll .mhl and .sha256 manifests on Primary (and Backup if clean)
        write_roll_manifest(&self.cfg.primary_root, &self.cfg.roll_name, &primary)?;
        if let (Some(b_root), Some(b_rep)) = (&self.cfg.backup_root, &backup) {
            if b_rep.failed_at_sample.is_none() {
                let _ = write_roll_manifest(b_root, &self.cfg.roll_name, b_rep);
            }
        }

        // Q23/Q34: 3rd full mirror post-take copy (WAVs + manifests)
        let mut third_copied = 0usize;
        if let Some(third_root) = &self.cfg.third_mirror_root {
            for part in &primary.parts {
                if let Ok(rel) = part.path.strip_prefix(&self.cfg.primary_root) {
                    let dst = third_root.join(rel);
                    if copy_and_verify(&part.path, &dst).is_ok() {
                        third_copied += 1;
                    }
                }
            }
            let _ = write_roll_manifest(third_root, &self.cfg.roll_name, &primary);
        }

        Ok(MirrorTakeSummary {
            primary,
            backup,
            primary_backup_verified: verified,
            backup_needs_catchup: needs_catchup,
            third_mirror_copied: third_copied,
            alerts,
        })
    }
}

/// Q37 Metadata Edit Propagation: apply an in-place BWF/iXML re-tag across all connected drive roots
/// and record any offline drive roots that must be resynced on reconnect.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PropagationResult {
    pub updated_roots: Vec<PathBuf>,
    pub pending_offline_roots: Vec<PathBuf>,
}

pub fn propagate_metadata_retag(
    drive_roots: &[PathBuf],
    relative_take_path: &Path,
    update: &RetagUpdate,
) -> Result<PropagationResult> {
    let mut updated_roots = Vec::new();
    let mut pending_offline_roots = Vec::new();

    for root in drive_roots {
        let target = root.join(relative_take_path);
        if target.exists() {
            let _mode: RetagMode = retag_file(&target, update.clone())?;
            updated_roots.push(root.clone());
        } else {
            pending_offline_roots.push(root.clone());
        }
    }

    Ok(PropagationResult {
        updated_roots,
        pending_offline_roots,
    })
}

fn write_roll_manifest(root: &Path, roll_name: &str, report: &DriveTakeReport) -> Result<()> {
    let mut manifest = RollManifest::new(roll_name, "2026-01-01T00:00:00Z");
    for part in &report.parts {
        let rel = part
            .path
            .strip_prefix(root)
            .unwrap_or(&part.path)
            .to_string_lossy()
            .to_string();
        manifest.upsert(MhlEntry::from_checksums(rel, &part.checksums));
    }
    manifest.write_to_dir(root)?;
    Ok(())
}

pub(crate) fn copy_and_verify(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = dst.with_extension("rr-copy-tmp");
    fs::copy(src, &tmp)?;
    verify_mirror_pair(src, &tmp)?;
    fs::rename(&tmp, dst)?;
    Ok(())
}
