//! One take through the speech engine.

use super::{
    lower_priority, rolling, whisper, TranscribeJob, TranscriptReadyEvent, WorkerSegment,
    WorkerWord, POLL,
};
use crate::cart::engine_bridge::DesktopEngine;
use crate::system::stay_alive::lock;
use rr_intelligence::{parse_whisper_full_json, TranscriptSegment};
use rr_storage::{live_follow_pack_status, resolve_current_exe_paths, WhisperModelStatus};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;

pub(super) enum Outcome {
    /// `None` = nothing was said.
    Done(Option<TranscriptReadyEvent>),
    Failed(String),
    Interrupted,
}

pub(super) fn transcribe(job: &TranscribeJob, engine: &Mutex<DesktopEngine>) -> Outcome {
    let dir = resolve_current_exe_paths(None, false).models_dir;
    if let Some((program, model)) = whisper(&dir) {
        return with_whisper(job, engine, &program, &dir, &model);
    }
    let pack = live_follow_pack_status(&dir);
    if !pack.installed {
        // `takeReviewStore.ts` knows these words: they are no longer true after an install.
        return Outcome::Failed("no speech recognition is installed".into());
    }
    // This thread does nothing but transcripts.
    crate::script::live_follow::worker::lower_thread_priority();
    match crate::script::take_speech::listen(&job.wav, &pack, || rolling(engine)) {
        Ok(None) => Outcome::Interrupted,
        Ok(Some(said)) => ready(job, "live-follow", said),
        Err(e) => Outcome::Failed(e),
    }
}

/// The finished transcript, with the timecode of the take on every phrase.
pub(super) fn ready(job: &TranscribeJob, model_id: &str, said: Vec<TranscriptSegment>) -> Outcome {
    let segments: Vec<WorkerSegment> = said
        .into_iter()
        .map(|s| WorkerSegment {
            start_sec: s.start_sec,
            end_sec: s.end_sec,
            timecode: job.timecode_at(s.start_sec).unwrap_or(s.timecode),
            text: s.text,
            confidence: s.confidence,
            words: s
                .words
                .into_iter()
                .map(|w| WorkerWord {
                    timecode: job.timecode_at(w.start_sec),
                    start_sec: w.start_sec,
                    end_sec: w.end_sec,
                    text: w.text,
                })
                .collect(),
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
        model_id: model_id.to_owned(),
        segments,
    }))
}

pub(super) fn with_whisper(
    job: &TranscribeJob,
    engine: &Mutex<DesktopEngine>,
    program: &Path,
    models_dir: &Path,
    model: &WhisperModelStatus,
) -> Outcome {
    let safe_id: String = job
        .take_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    // Beside the recordings and not in the computer's temp folder: it is what was said.
    let main = lock(engine).recorder_primary_dir();
    let dir = Path::new(&main).join(".resonate").join("cache");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return Outcome::Failed(format!("{}: {e}", dir.display()));
    }
    let json_base = dir.join(format!("rr-whisper-{safe_id}"));
    let json_path = json_base.with_extension("json");
    let mut cmd = Command::new(program);
    cmd.arg("-m")
        .arg(models_dir.join(&model.filename))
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
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return Outcome::Failed(format!("whisper-cli did not start: {e}")),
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
        return Outcome::Failed("whisper-cli stopped with an error".into());
    }
    ready(
        job,
        &model.id,
        parse_whisper_full_json(&json, &job.tc_start),
    )
}
