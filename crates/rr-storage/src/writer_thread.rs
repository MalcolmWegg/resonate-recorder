//! Dedicated non-blocking per-drive writer thread with bounded RAM write-behind queue
//! (`64–256 MB`, default `128 MB`), sample-accurate `_PART2` auto-split, periodic header flush,
//! and zero-copy `Arc<[f32]>` fan-out across mirrored drives (`docs/RELIABILITY_AND_DPC.md` §4.2, §4.4).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{bounded, Receiver, Sender, TrySendError};
use rr_bwf::BwfWriter;

use crate::checksum::hash_file_readback;
use crate::error::{Result, StorageError};
use crate::health::{WriteLatencyTracker, QUEUE_CRITICAL_RATIO, QUEUE_WARN_RATIO};
use crate::template::part_continuation_path;
pub use crate::writer_types::{
    AutoSplitMode, DriveFaultInjection, DriveTakeReport, DriveWriterConfig, WrittenPartInfo,
    DEFAULT_QUEUE_BYTES, MAX_QUEUE_BYTES, MIN_QUEUE_BYTES,
};

enum WriterCommand {
    Samples {
        data: Arc<[f32]>,
        byte_estimate: usize,
    },
    ForceSplit,
    FlushHeader,
    Finalize,
}

struct WriterSharedState {
    queued_bytes: Arc<AtomicUsize>,
    frames_written: Arc<AtomicU64>,
    healthy: Arc<AtomicBool>,
    failure_sample: Arc<AtomicU64>,
    failure_reason: Arc<Mutex<Option<String>>>,
}

/// Non-blocking handle feeding a dedicated background disk writer thread.
pub struct DriveWriterHandle {
    drive_label: String,
    tx: Sender<WriterCommand>,
    shared: WriterSharedState,
    queue_capacity_bytes: usize,
    thread: Option<JoinHandle<DriveTakeReport>>,
}

impl DriveWriterHandle {
    /// Spawn a dedicated writer thread for one drive and immediately create its initial BWF file.
    pub fn spawn(cfg: DriveWriterConfig) -> Result<Self> {
        let queue_cap = cfg
            .queue_capacity_bytes
            .clamp(MIN_QUEUE_BYTES, MAX_QUEUE_BYTES);
        let initial_writer = BwfWriter::create(&cfg.path, cfg.bwf_config.clone())?;

        let (tx, rx) = bounded::<WriterCommand>(4096);
        let shared = WriterSharedState {
            queued_bytes: Arc::new(AtomicUsize::new(0)),
            frames_written: Arc::new(AtomicU64::new(0)),
            healthy: Arc::new(AtomicBool::new(true)),
            failure_sample: Arc::new(AtomicU64::new(u64::MAX)),
            failure_reason: Arc::new(Mutex::new(None)),
        };

        let label = cfg.drive_label.clone();
        let worker_shared = WriterSharedState {
            queued_bytes: Arc::clone(&shared.queued_bytes),
            frames_written: Arc::clone(&shared.frames_written),
            healthy: Arc::clone(&shared.healthy),
            failure_sample: Arc::clone(&shared.failure_sample),
            failure_reason: Arc::clone(&shared.failure_reason),
        };

        let handle = thread::Builder::new()
            .name(format!("rr-writer-{}", cfg.drive_label))
            .spawn(move || run_writer_loop(cfg, initial_writer, rx, worker_shared))
            .map_err(StorageError::Io)?;

        Ok(Self {
            drive_label: label,
            tx,
            shared,
            queue_capacity_bytes: queue_cap,
            thread: Some(handle),
        })
    }

    /// Enqueue shared interleaved `f32` audio samples without blocking disk I/O.
    pub fn enqueue_samples(&self, samples: Arc<[f32]>) -> Result<()> {
        if !self.shared.healthy.load(Ordering::Acquire) {
            let pos = self.shared.failure_sample.load(Ordering::Relaxed);
            return Err(StorageError::DriveDisconnected {
                drive: self.drive_label.clone(),
                sample_position: if pos == u64::MAX { 0 } else { pos },
            });
        }
        let bytes = std::mem::size_of_val(samples.as_ref());
        let current = self.shared.queued_bytes.load(Ordering::Relaxed);
        if current.saturating_add(bytes) > self.queue_capacity_bytes {
            return Err(StorageError::QueueOverflow {
                drive: self.drive_label.clone(),
                dropped_frames: samples.len() as u64,
            });
        }
        self.shared.queued_bytes.fetch_add(bytes, Ordering::Relaxed);
        match self.tx.try_send(WriterCommand::Samples {
            data: samples,
            byte_estimate: bytes,
        }) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                self.shared.queued_bytes.fetch_sub(bytes, Ordering::Relaxed);
                Err(StorageError::QueueOverflow {
                    drive: self.drive_label.clone(),
                    dropped_frames: 0,
                })
            }
            Err(TrySendError::Disconnected(_)) => {
                self.shared.queued_bytes.fetch_sub(bytes, Ordering::Relaxed);
                Err(StorageError::DriveDisconnected {
                    drive: self.drive_label.clone(),
                    sample_position: self.shared.frames_written.load(Ordering::Relaxed),
                })
            }
        }
    }

    pub fn request_split(&self) {
        let _ = self.tx.try_send(WriterCommand::ForceSplit);
    }

    pub fn request_flush_header(&self) {
        let _ = self.tx.try_send(WriterCommand::FlushHeader);
    }

    #[inline]
    pub fn queue_fill_ratio(&self) -> f32 {
        (self.shared.queued_bytes.load(Ordering::Relaxed) as f32)
            / (self.queue_capacity_bytes as f32)
    }

    #[inline]
    pub fn is_queue_warning(&self) -> bool {
        self.queue_fill_ratio() >= QUEUE_WARN_RATIO
    }

    #[inline]
    pub fn is_queue_critical(&self) -> bool {
        self.queue_fill_ratio() >= QUEUE_CRITICAL_RATIO
    }

    #[inline]
    pub fn queued_bytes(&self) -> usize {
        self.shared.queued_bytes.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn queue_capacity_bytes(&self) -> usize {
        self.queue_capacity_bytes
    }

    #[inline]
    pub fn is_healthy(&self) -> bool {
        self.shared.healthy.load(Ordering::Acquire)
    }

    #[inline]
    pub fn frames_written(&self) -> u64 {
        self.shared.frames_written.load(Ordering::Relaxed)
    }

    pub fn failure_info(&self) -> Option<(u64, String)> {
        if self.is_healthy() {
            return None;
        }
        let sample = self.shared.failure_sample.load(Ordering::Relaxed);
        let msg = self
            .shared
            .failure_reason
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .unwrap_or_else(|| "unknown drive error".into());
        Some((if sample == u64::MAX { 0 } else { sample }, msg))
    }

    /// Let the writer start closing its file, without waiting for it.
    pub(crate) fn begin_finalize(&self) {
        let _ = self.tx.try_send(WriterCommand::Finalize);
    }

    /// Flush all queued blocks, finalize BWF file cleanly, compute checksums, and join thread.
    pub fn finalize(mut self) -> Result<DriveTakeReport> {
        let _ = self.tx.send(WriterCommand::Finalize);
        if let Some(handle) = self.thread.take() {
            handle.join().map_err(|_| {
                StorageError::InvalidConfig(format!(
                    "writer thread '{}' panicked",
                    self.drive_label
                ))
            })
        } else {
            Ok(DriveTakeReport {
                drive_label: self.drive_label.clone(),
                parts: Vec::new(),
                total_frames: self.frames_written(),
                failed_at_sample: None,
                failure_reason: None,
                write_latency_us: (0, 0, 0),
            })
        }
    }
}

struct PartState {
    writer: Option<BwfWriter>,
    path: PathBuf,
    part_num: u32,
    part_frames: u64,
    part_time_ref: u64,
    parts: Vec<WrittenPartInfo>,
}

impl PartState {
    fn rollover(&mut self, cfg: &DriveWriterConfig, next_time_ref: u64) -> Result<()> {
        if let Some(w) = self.writer.take() {
            w.finalize()?;
            let checksums = hash_file_readback(Path::new(&self.path))?;
            self.parts.push(WrittenPartInfo {
                part_number: self.part_num,
                path: self.path.clone(),
                frames_written: self.part_frames,
                start_time_reference: self.part_time_ref,
                checksums,
            });
        }
        self.part_num += 1;
        let next_path = part_continuation_path(&cfg.path, self.part_num);
        let mut next_bwf = cfg.bwf_config.clone();
        next_bwf.bext.time_reference = next_time_ref;
        next_bwf.cues = None;
        self.writer = Some(BwfWriter::create(&next_path, next_bwf)?);
        self.path = next_path;
        self.part_frames = 0;
        self.part_time_ref = next_time_ref;
        Ok(())
    }
}

fn run_writer_loop(
    cfg: DriveWriterConfig,
    initial_writer: BwfWriter,
    rx: Receiver<WriterCommand>,
    shared: WriterSharedState,
) -> DriveTakeReport {
    let ch = cfg.bwf_config.format.channels as usize;
    let frame_bytes = cfg.bwf_config.format.block_align() as u64;
    let base_time_ref = cfg.bwf_config.bext.time_reference;
    let max_part_frames = cfg
        .auto_split
        .max_frames_per_part(cfg.bwf_config.format.sample_rate, frame_bytes);

    let mut ps = PartState {
        writer: Some(initial_writer),
        path: cfg.path.clone(),
        part_num: 1,
        part_frames: 0,
        part_time_ref: base_time_ref,
        parts: Vec::new(),
    };
    let mut total_frames = 0u64;
    let mut total_bytes = 0u64;
    let mut latency = WriteLatencyTracker::default();
    let mut failed_at: Option<u64> = None;
    let mut fail_msg: Option<String> = None;

    let mark_failed =
        |pos: u64, msg: String, failed_at: &mut Option<u64>, fail_msg: &mut Option<String>| {
            if failed_at.is_none() {
                *failed_at = Some(pos);
                *fail_msg = Some(msg.clone());
                shared.failure_sample.store(pos, Ordering::Relaxed);
                if let Ok(mut g) = shared.failure_reason.lock() {
                    *g = Some(msg);
                }
                shared.healthy.store(false, Ordering::Release);
            }
        };

    while let Ok(cmd) = rx.recv() {
        match cmd {
            WriterCommand::Samples {
                data,
                byte_estimate,
            } => {
                shared
                    .queued_bytes
                    .fetch_sub(byte_estimate, Ordering::Relaxed);
                if failed_at.is_some() {
                    continue;
                }
                if let DriveFaultInjection::SlowWriteStallMs(ms) = cfg.fault_injection {
                    if ms > 0 {
                        thread::sleep(Duration::from_millis(ms));
                    }
                }
                let mut offset_frames = 0usize;
                let total_in_frames = data.len() / ch.max(1);

                while offset_frames < total_in_frames {
                    match cfg.fault_injection {
                        DriveFaultInjection::DisconnectAtFrame(at) if total_frames >= at => {
                            mark_failed(
                                total_frames,
                                format!("simulated drive disconnect at frame {total_frames}"),
                                &mut failed_at,
                                &mut fail_msg,
                            );
                            break;
                        }
                        DriveFaultInjection::EnospcAtBytes(at) if total_bytes >= at => {
                            mark_failed(
                                total_frames,
                                format!("ENOSPC simulated disk full at {total_bytes} bytes"),
                                &mut failed_at,
                                &mut fail_msg,
                            );
                            break;
                        }
                        _ => {}
                    }

                    let remaining = total_in_frames - offset_frames;
                    let chunk_frames = if let Some(limit) = max_part_frames {
                        let room = limit.saturating_sub(ps.part_frames) as usize;
                        if room == 0 {
                            if let Err(e) = ps.rollover(&cfg, base_time_ref + total_frames) {
                                mark_failed(
                                    total_frames,
                                    e.to_string(),
                                    &mut failed_at,
                                    &mut fail_msg,
                                );
                                break;
                            }
                            continue;
                        }
                        remaining.min(room)
                    } else {
                        remaining
                    };

                    let start_s = offset_frames * ch;
                    let end_s = (offset_frames + chunk_frames) * ch;
                    let t0 = Instant::now();
                    if let Some(w) = ps.writer.as_mut() {
                        if let Err(e) = w.write_interleaved_f32(&data[start_s..end_s]) {
                            mark_failed(total_frames, e.to_string(), &mut failed_at, &mut fail_msg);
                            break;
                        }
                    }
                    latency.record(t0.elapsed().as_micros() as u64);

                    offset_frames += chunk_frames;
                    ps.part_frames += chunk_frames as u64;
                    total_frames += chunk_frames as u64;
                    total_bytes += (chunk_frames as u64) * frame_bytes;
                    shared.frames_written.store(total_frames, Ordering::Relaxed);
                }
            }
            WriterCommand::ForceSplit => {
                if failed_at.is_none() && ps.part_frames > 0 {
                    if let Err(e) = ps.rollover(&cfg, base_time_ref + total_frames) {
                        mark_failed(total_frames, e.to_string(), &mut failed_at, &mut fail_msg);
                    }
                }
            }
            WriterCommand::FlushHeader => {
                if failed_at.is_none() {
                    if let Some(w) = ps.writer.as_mut() {
                        let _ = w.flush_header();
                    }
                }
            }
            WriterCommand::Finalize => break,
        }
    }

    if let Some(w) = ps.writer.take() {
        if w.finalize().is_ok() {
            if let Ok(checksums) = hash_file_readback(&ps.path) {
                ps.parts.push(WrittenPartInfo {
                    part_number: ps.part_num,
                    path: ps.path,
                    frames_written: ps.part_frames,
                    start_time_reference: ps.part_time_ref,
                    checksums,
                });
            }
        }
    }

    DriveTakeReport {
        drive_label: cfg.drive_label,
        parts: ps.parts,
        total_frames,
        failed_at_sample: failed_at,
        failure_reason: fail_msg,
        write_latency_us: latency.stats(),
    }
}
