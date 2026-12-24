//! Offline `whisper.cpp` background transcription worker (`SIGNATURE_FEATURES.md` §1,
//! `BUILD_PLAN.md` M7, Q53/Q54).
//!
//! Strictly non-RT: runs post-take transcription on a detached background worker thread,
//! automatically pauses whenever DPC latency exceeds `1.0 ms` (`DPC_PAUSE_THRESHOLD_US`),
//! and degrades gracefully if the local `whisper.cpp` binary or model is unavailable.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::error::{IntelligenceError, Result};
use crate::transcript::{
    export_transcript_files, save_transcript_nda, TakeTranscript, TranscriptSegment,
};

/// Automatic DPC pause threshold (`BUILD_PLAN.md` M7: pause Whisper if DPC > 1.0 ms).
pub const DPC_PAUSE_THRESHOLD_US: u64 = 1_000;

/// Work item submitted to the background offline transcription queue after `STOP`.
#[derive(Debug, Clone)]
pub struct TranscriptionJob {
    pub take_id: String,
    pub roll: String,
    pub scene: String,
    pub take: u32,
    pub wav_path: PathBuf,
    pub start_timecode: String,
    pub model_id: String,
    pub language: String,
    /// Optional project root for Q54 Strict NDA persistence + `.srt`/`.txt` export.
    pub project_dir: Option<PathBuf>,
    /// Optional directory where `.srt` and `.txt` exports should be written.
    pub export_dir: Option<PathBuf>,
}

/// Pluggable offline transcription backend (`whisper.cpp` CLI or deterministic test backend).
pub trait TranscriptionBackend: Send + Sync {
    fn transcribe(&self, job: &TranscriptionJob) -> Result<Vec<TranscriptSegment>>;
}

/// Production `whisper.cpp` CLI runner invoking local pre-downloaded `.bin` models.
#[derive(Debug, Clone)]
pub struct WhisperCliBackend {
    pub binary_path: PathBuf,
    pub models_dir: PathBuf,
    pub threads: usize,
}

impl WhisperCliBackend {
    pub fn new(binary_path: PathBuf, models_dir: PathBuf) -> Self {
        Self {
            binary_path,
            models_dir,
            threads: 2,
        }
    }

    fn resolve_model_file(&self, model_id: &str) -> Result<PathBuf> {
        let filename = format!("ggml-{model_id}.bin");
        let path = self.models_dir.join(filename);
        if !path.is_file() {
            return Err(IntelligenceError::BackendUnavailable(format!(
                "whisper model not installed at {}",
                path.display()
            )));
        }
        Ok(path)
    }
}

impl TranscriptionBackend for WhisperCliBackend {
    fn transcribe(&self, job: &TranscriptionJob) -> Result<Vec<TranscriptSegment>> {
        if !self.binary_path.is_file() {
            return Err(IntelligenceError::BackendUnavailable(format!(
                "whisper.cpp binary not found at {}",
                self.binary_path.display()
            )));
        }
        let model_path = self.resolve_model_file(&job.model_id)?;
        let output = Command::new(&self.binary_path)
            .arg("-m")
            .arg(&model_path)
            .arg("-f")
            .arg(&job.wav_path)
            .arg("-l")
            .arg(&job.language)
            .arg("-t")
            .arg(self.threads.max(1).to_string())
            .arg("--no-prints")
            .output()
            .map_err(|e| {
                IntelligenceError::BackendUnavailable(format!("failed to spawn whisper.cpp: {e}"))
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(IntelligenceError::BackendUnavailable(format!(
                "whisper.cpp exited with {}: {}",
                output.status,
                stderr.trim()
            )));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        Ok(parse_whisper_timestamped_lines(
            &stdout,
            &job.start_timecode,
        ))
    }
}

/// Parse standard `whisper.cpp` stdout lines (`[00:00:01.000 --> 00:00:04.250]  Hello there.`).
pub fn parse_whisper_timestamped_lines(
    stdout: &str,
    base_timecode: &str,
) -> Vec<TranscriptSegment> {
    let mut segments = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix('[') else {
            continue;
        };
        let Some((ts_part, text_part)) = rest.split_once(']') else {
            continue;
        };
        let Some((start_str, end_str)) = ts_part.split_once("-->") else {
            continue;
        };
        let Some(start_sec) = parse_hms_seconds(start_str.trim()) else {
            continue;
        };
        let Some(end_sec) = parse_hms_seconds(end_str.trim()) else {
            continue;
        };
        let text = text_part.trim();
        if text.is_empty() {
            continue;
        }
        segments.push(TranscriptSegment {
            start_sec,
            end_sec,
            timecode: offset_timecode_approx(base_timecode, start_sec),
            text: text.to_owned(),
            confidence: 0.92,
            words: Vec::new(),
        });
    }
    segments
}

fn parse_hms_seconds(raw: &str) -> Option<f64> {
    let normalized = raw.replace(',', ".");
    let mut parts = normalized.split(':');
    let h: f64 = parts.next()?.parse().ok()?;
    let m: f64 = parts.next()?.parse().ok()?;
    let s: f64 = parts.next()?.parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + s)
}

/// Add whole seconds to a `HH:MM:SS:FF` base timecode string (24-hour wrap safe).
pub fn offset_timecode_approx(base_tc: &str, offset_sec: f64) -> String {
    let parts: Vec<&str> = base_tc.split([':', ';']).collect();
    if parts.len() != 4 {
        return base_tc.to_owned();
    }
    let Ok(h) = parts[0].parse::<u64>() else {
        return base_tc.to_owned();
    };
    let Ok(m) = parts[1].parse::<u64>() else {
        return base_tc.to_owned();
    };
    let Ok(s) = parts[2].parse::<u64>() else {
        return base_tc.to_owned();
    };
    let ff = parts[3];
    let add = offset_sec.max(0.0).floor() as u64;
    let total = (h * 3600 + m * 60 + s + add) % 86_400;
    let nh = total / 3600;
    let nm = (total % 3600) / 60;
    let ns = total % 60;
    format!("{nh:02}:{nm:02}:{ns:02}:{ff}")
}

/// Deterministic offline backend for integration tests and headless simulation.
#[derive(Debug, Clone)]
pub struct DeterministicTranscriptBackend {
    pub canned_lines: Vec<(f64, f64, String)>,
}

impl DeterministicTranscriptBackend {
    pub fn new(canned_lines: Vec<(f64, f64, String)>) -> Self {
        Self { canned_lines }
    }
}

impl TranscriptionBackend for DeterministicTranscriptBackend {
    fn transcribe(&self, job: &TranscriptionJob) -> Result<Vec<TranscriptSegment>> {
        if !job.wav_path.as_os_str().is_empty() && !Path::new(&job.wav_path).exists() {
            return Err(IntelligenceError::InvalidInput(format!(
                "take wav does not exist: {}",
                job.wav_path.display()
            )));
        }
        Ok(self
            .canned_lines
            .iter()
            .map(|(start, end, text)| TranscriptSegment {
                start_sec: *start,
                end_sec: *end,
                timecode: offset_timecode_approx(&job.start_timecode, *start),
                text: text.clone(),
                confidence: 0.96,
                words: Vec::new(),
            })
            .collect())
    }
}

/// Completed job outcome emitted by `TranscriptWorker`.
#[derive(Debug, Clone)]
pub enum TranscriptOutcome {
    Completed {
        transcript: Box<TakeTranscript>,
        nda_json_path: Option<PathBuf>,
        srt_path: Option<PathBuf>,
        txt_path: Option<PathBuf>,
    },
    Degraded {
        take_id: String,
        reason: String,
    },
}

struct WorkerShared {
    queue: Mutex<VecDeque<TranscriptionJob>>,
    completed: Mutex<Vec<TranscriptOutcome>>,
    wake: Condvar,
    stop: AtomicBool,
    dpc_us: AtomicU64,
    recording_active: AtomicBool,
}

/// Non-RT background transcription worker obeying DPC > 1ms auto-pause and Capture-Always-Wins.
pub struct TranscriptWorker {
    shared: Arc<WorkerShared>,
    handle: Option<JoinHandle<()>>,
}

impl TranscriptWorker {
    /// Start the background offline transcription thread.
    pub fn start(backend: Arc<dyn TranscriptionBackend>) -> Result<Self> {
        let shared = Arc::new(WorkerShared {
            queue: Mutex::new(VecDeque::new()),
            completed: Mutex::new(Vec::new()),
            wake: Condvar::new(),
            stop: AtomicBool::new(false),
            dpc_us: AtomicU64::new(0),
            recording_active: AtomicBool::new(false),
        });
        let worker_shared = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name("rr-whisper-bg".to_owned())
            .spawn(move || worker_loop(worker_shared, backend))?;
        Ok(Self {
            shared,
            handle: Some(handle),
        })
    }

    /// Enqueue a completed take for offline transcription (non-blocking).
    pub fn enqueue(&self, job: TranscriptionJob) {
        if let Ok(mut q) = self.shared.queue.lock() {
            q.push_back(job);
            self.shared.wake.notify_one();
        }
    }

    /// Update live DPC latency in microseconds; values `> 1000 us` auto-pause background work.
    pub fn update_dpc_latency_us(&self, dpc_us: u64) {
        self.shared.dpc_us.store(dpc_us, Ordering::SeqCst);
        if dpc_us <= DPC_PAUSE_THRESHOLD_US {
            self.shared.wake.notify_one();
        }
    }

    /// Notify worker when recording is active so post-take jobs yield to primary capture.
    pub fn set_recording_active(&self, active: bool) {
        self.shared.recording_active.store(active, Ordering::SeqCst);
        if !active {
            self.shared.wake.notify_one();
        }
    }

    /// Returns `true` when background transcription is currently auto-paused due to DPC > 1ms.
    pub fn is_dpc_paused(&self) -> bool {
        self.shared.dpc_us.load(Ordering::SeqCst) > DPC_PAUSE_THRESHOLD_US
    }

    /// Drain all completed or gracefully degraded transcription outcomes.
    pub fn drain_outcomes(&self) -> Vec<TranscriptOutcome> {
        self.shared
            .completed
            .lock()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default()
    }

    /// Pending queue length.
    pub fn pending_count(&self) -> usize {
        self.shared.queue.lock().map(|q| q.len()).unwrap_or(0)
    }

    /// Stop and join the background worker cleanly.
    pub fn shutdown(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.wake.notify_all();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for TranscriptWorker {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn worker_loop(shared: Arc<WorkerShared>, backend: Arc<dyn TranscriptionBackend>) {
    while !shared.stop.load(Ordering::SeqCst) {
        let job_opt = {
            let Ok(mut guard) = shared.queue.lock() else {
                break;
            };
            if guard.is_empty()
                || shared.dpc_us.load(Ordering::SeqCst) > DPC_PAUSE_THRESHOLD_US
                || shared.recording_active.load(Ordering::SeqCst)
            {
                let _ = shared.wake.wait_timeout(guard, Duration::from_millis(25));
                None
            } else {
                guard.pop_front()
            }
        };

        let Some(job) = job_opt else {
            continue;
        };
        let outcome = execute_job(&*backend, &job);
        if let Ok(mut done) = shared.completed.lock() {
            done.push(outcome);
        }
    }
}

fn execute_job(backend: &dyn TranscriptionBackend, job: &TranscriptionJob) -> TranscriptOutcome {
    match backend.transcribe(job) {
        Ok(segments) => {
            let transcript = TakeTranscript::from_segments(
                job.take_id.clone(),
                job.roll.clone(),
                job.scene.clone(),
                job.take,
                job.wav_path.clone(),
                job.model_id.clone(),
                job.language.clone(),
                segments,
            );
            let nda_json_path = job
                .project_dir
                .as_deref()
                .and_then(|dir| save_transcript_nda(dir, &transcript).ok());
            let (srt_path, txt_path) = job
                .export_dir
                .as_deref()
                .and_then(|dir| {
                    let stem = job
                        .wav_path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&job.take_id);
                    export_transcript_files(&transcript, dir, stem).ok()
                })
                .map(|(s, t)| (Some(s), Some(t)))
                .unwrap_or((None, None));
            TranscriptOutcome::Completed {
                transcript: Box::new(transcript),
                nda_json_path,
                srt_path,
                txt_path,
            }
        }
        Err(err) => TranscriptOutcome::Degraded {
            take_id: job.take_id.clone(),
            reason: err.to_string(),
        },
    }
}
