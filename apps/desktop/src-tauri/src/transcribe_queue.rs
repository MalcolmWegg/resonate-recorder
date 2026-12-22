//! Post-take Whisper queue. One background worker transcribes takes in order, never while a
//! take is rolling (a running job is stopped and re-queued the moment REC starts), at the
//! lowest CPU priority, and keeps each transcript next to its take as `<take>.transcript.json`
//! so it survives a restart.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use rr_intelligence::parse_whisper_full_json;
use rr_storage::{list_whisper_models, resolve_current_exe_paths};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use crate::commands::SharedEngine;
use crate::engine_bridge::DesktopEngine;
use crate::types::{TakeDto, UiTransportState};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptReadyEvent {
    pub take_id: String,
    pub roll: String,
    pub scene: String,
    pub take: u32,
    pub text: String,
    pub model_id: String,
    /// Sentence-level segments with real times from whisper's token offsets.
    pub segments: Vec<WorkerSegment>,
}

/// One transcript segment as the frontend stores it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerSegment {
    pub start_sec: f64,
    pub end_sec: f64,
    pub timecode: String,
    pub text: String,
    pub confidence: f32,
}

/// A recorded take waiting for its transcript.
#[derive(Debug, Clone)]
pub struct TranscribeJob {
    pub wav: PathBuf,
    pub take_id: String,
    pub roll: String,
    pub scene: String,
    pub take: u32,
    pub tc_start: String,
}

#[derive(Default)]
struct Queue {
    jobs: Mutex<VecDeque<TranscribeJob>>,
    ready: Condvar,
}

static QUEUE: OnceLock<Arc<Queue>> = OnceLock::new();
const POLL: Duration = Duration::from_millis(250);

/// Queue a take for transcription (starts the worker on first use).
pub fn enqueue(job: TranscribeJob, engine: Arc<Mutex<DesktopEngine>>, app: AppHandle) {
    let q = QUEUE.get_or_init(|| {
        let q = Arc::new(Queue::default());
        let worker_q = Arc::clone(&q);
        let _ = std::thread::Builder::new()
            .name("rr-whisper-queue".into())
            .spawn(move || worker(&worker_q, &engine, &app));
        q
    });
    q.jobs
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push_back(job);
    q.ready.notify_one();
}

/// Transcript file kept beside the take's audio.
pub fn sidecar_path(wav: &Path) -> PathBuf {
    wav.with_extension("transcript.json")
}

/// Every saved transcript for the takes in the log (newest take first, as the log is).
pub fn load_saved(takes: &[TakeDto]) -> Vec<TranscriptReadyEvent> {
    takes
        .iter()
        .filter_map(|t| t.file_path.as_deref())
        .filter_map(|fp| std::fs::read_to_string(sidecar_path(Path::new(fp))).ok())
        .filter_map(|json| serde_json::from_str(&json).ok())
        .collect()
}

#[tauri::command]
pub fn load_take_transcripts(engine: State<'_, SharedEngine>) -> Vec<TranscriptReadyEvent> {
    let takes = engine
        .0
        .lock()
        .map(|g| g.state.takes.clone())
        .unwrap_or_default();
    load_saved(&takes)
}

fn rolling(engine: &Mutex<DesktopEngine>) -> bool {
    engine
        .lock()
        .map(|g| !matches!(g.state.transport, UiTransportState::Idle))
        .unwrap_or(false)
}

fn worker(q: &Queue, engine: &Mutex<DesktopEngine>, app: &AppHandle) {
    loop {
        let job = {
            let mut jobs = q.jobs.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if let Some(j) = jobs.pop_front() {
                    break j;
                }
                jobs = q.ready.wait(jobs).unwrap_or_else(PoisonError::into_inner);
            }
        };
        while rolling(engine) {
            std::thread::sleep(POLL);
        }
        match transcribe(&job, engine) {
            Outcome::Interrupted => {
                q.jobs
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push_front(job);
            }
            Outcome::Done(Some(ev)) => {
                if let Ok(json) = serde_json::to_string(&ev) {
                    let _ = std::fs::write(sidecar_path(&job.wav), json);
                }
                let _ = app.emit("transcript-ready", ev);
            }
            Outcome::Done(None) => {}
        }
    }
}

enum Outcome {
    Done(Option<TranscriptReadyEvent>),
    Interrupted,
}

fn transcribe(job: &TranscribeJob, engine: &Mutex<DesktopEngine>) -> Outcome {
    let paths = resolve_current_exe_paths(None, false);
    let Some(model) = list_whisper_models(&paths.models_dir)
        .into_iter()
        .find(|m| m.installed)
    else {
        return Outcome::Done(None);
    };
    let safe_id: String = job
        .take_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let json_base = std::env::temp_dir().join(format!("rr-whisper-{safe_id}"));
    let json_path = json_base.with_extension("json");
    let mut cmd = Command::new("whisper-cli");
    cmd.arg("-m")
        .arg(paths.models_dir.join(&model.filename))
        .arg("-f")
        .arg(&job.wav)
        .args(["-t", "2", "-np", "-ojf", "-of"])
        .arg(&json_base)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW | IDLE_PRIORITY_CLASS: no console flash, lowest CPU class.
        cmd.creation_flags(0x0800_0000 | 0x0000_0040);
    }
    let Ok(mut child) = cmd.spawn() else {
        return Outcome::Done(None);
    };
    lower_priority(child.id());
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if rolling(engine) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&json_path);
                return Outcome::Interrupted;
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(_) => {
                let _ = child.kill();
                break false;
            }
        }
    };
    let json = std::fs::read_to_string(&json_path).unwrap_or_default();
    let _ = std::fs::remove_file(&json_path);
    if !ok {
        return Outcome::Done(None);
    }
    let segments: Vec<WorkerSegment> = parse_whisper_full_json(&json, &job.tc_start)
        .into_iter()
        .map(|s| WorkerSegment {
            start_sec: s.start_sec,
            end_sec: s.end_sec,
            timecode: s.timecode,
            text: s.text,
            confidence: s.confidence,
        })
        .collect();
    let text = segments
        .iter()
        .map(|s| s.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    if text.is_empty() {
        return Outcome::Done(None);
    }
    Outcome::Done(Some(TranscriptReadyEvent {
        take_id: job.take_id.clone(),
        roll: job.roll.clone(),
        scene: job.scene.clone(),
        take: job.take,
        text,
        model_id: model.id.to_owned(),
        segments,
    }))
}

#[cfg(unix)]
fn lower_priority(pid: u32) {
    // SAFETY: setpriority only changes the scheduling priority of our own child process.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, pid as libc::id_t, 19);
    }
}

#[cfg(not(unix))]
fn lower_priority(_pid: u32) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecar_sits_next_to_the_take() {
        let p = sidecar_path(Path::new("/rolls/S001/14_T03.WAV"));
        assert_eq!(p, PathBuf::from("/rolls/S001/14_T03.transcript.json"));
    }

    #[test]
    fn saved_transcripts_round_trip() {
        let dir = std::env::temp_dir().join(format!("rr-tq-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let wav = dir.join("14_T01.WAV");
        let ev = TranscriptReadyEvent {
            take_id: "t1".into(),
            roll: "S001".into(),
            scene: "14".into(),
            take: 1,
            text: "hello".into(),
            model_id: "base.en".into(),
            segments: vec![],
        };
        let _ = std::fs::write(
            sidecar_path(&wav),
            serde_json::to_string(&ev).unwrap_or_default(),
        );
        let take = TakeDto {
            id: "t1".into(),
            scene: "14".into(),
            take: 1,
            roll: "S001".into(),
            tc_start: "01:00:00:00".into(),
            duration_secs: 1.0,
            duration_tc: "00:00:01".into(),
            track_count: 2,
            circled: false,
            wild_track: false,
            false_take: false,
            notes: String::new(),
            filename: "14_T01.WAV".into(),
            file_path: Some(wav.display().to_string()),
            verified: false,
            track_names: Vec::new(),
            sample_rate: None,
            sha256: None,
            mirror_verified: None,
            backup_path: None,
        };
        let got = load_saved(&[take]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].take_id, "t1");
    }
}
