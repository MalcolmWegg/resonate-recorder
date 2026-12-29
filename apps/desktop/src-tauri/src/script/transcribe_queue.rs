//! Post-take Whisper queue. One background worker transcribes takes in order, never while a
//! take is rolling (a running job is stopped and re-queued the moment REC starts), at the
//! lowest CPU priority, and keeps each transcript next to its take as `<take>.transcript.json`
//! so it survives a restart.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use rr_intelligence::{parse_whisper_full_json, TranscriptSegment};
use rr_storage::{
    list_whisper_models, live_follow_pack_status, resolve_current_exe_paths, WhisperModelStatus,
};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::{FullStateDto, TakeDto, UiTransportState};
use crate::system::stay_alive::{caught, lock, start, Rounds};
use crate::timecode::tc_clock::{
    parse_frame_rate, samples_to_tc_str, tc_day_samples, tc_str_to_samples,
};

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
    /// Absent in transcripts made before words had their own times.
    #[serde(default)]
    pub words: Vec<WorkerWord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerWord {
    pub start_sec: f64,
    pub end_sec: f64,
    pub text: String,
    /// Absent in older transcripts; `load_saved` works it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timecode: Option<String>,
}

/// `transcript-status`: what became of a take that has no transcript (yet).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptStatusEvent {
    pub take_id: String,
    /// working | none | failed
    pub state: String,
    pub message: String,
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
    pub fps: String,
}

impl TranscribeJob {
    /// For the newest take, whoever stopped it. `None` when it has its transcript already.
    pub fn for_newest(state: &FullStateDto) -> Option<Self> {
        Self::for_take(state, &state.takes.first()?.id, None)
    }

    /// `fps` = the frame rate of the take, when it is not the one in use now.
    pub fn for_take(state: &FullStateDto, id: &str, fps: Option<String>) -> Option<Self> {
        let t = state.takes.iter().find(|t| t.id == id)?;
        let wav = PathBuf::from(t.file_path.as_deref()?);
        let fps = fps.unwrap_or_else(|| state.fps.clone());
        (!sidecar_path(&wav).exists()).then(|| Self::new(t, wav, fps))
    }

    fn new(t: &TakeDto, wav: PathBuf, fps: String) -> Self {
        Self {
            wav,
            take_id: t.id.clone(),
            roll: t.roll.clone(),
            scene: t.scene.clone(),
            take: t.take,
            tc_start: t.tc_start.clone(),
            fps,
        }
    }

    /// Timecode `secs` of real time into the take.
    fn timecode_at(&self, secs: f64) -> Option<String> {
        const SR: u32 = 48_000;
        let rate = parse_frame_rate(&self.fps);
        let start = tc_str_to_samples(&self.tc_start, &self.fps, SR).ok()?;
        let at = start + (secs.max(0.0) * f64::from(SR)) as u64;
        Some(samples_to_tc_str(at % tc_day_samples(rate, SR), rate, SR))
    }
}

#[derive(Default)]
struct Queue {
    jobs: Mutex<VecDeque<TranscribeJob>>,
    ready: Condvar,
}

static QUEUE: OnceLock<Arc<Queue>> = OnceLock::new();
const POLL: Duration = Duration::from_millis(250);

/// Queue a take for transcription (starts the worker on first use).
pub fn enqueue(job: TranscribeJob, engine: Arc<Mutex<DesktopEngine>>) {
    let q = QUEUE.get_or_init(|| {
        let q = Arc::new(Queue::default());
        let worker_q = Arc::clone(&q);
        start("rr-whisper-queue", move || worker(&worker_q, &engine));
        q
    });
    let mut jobs = q.jobs.lock().unwrap_or_else(PoisonError::into_inner);
    if jobs.iter().all(|j| j.wav != job.wav) {
        jobs.push_back(job);
        q.ready.notify_one();
    }
}

/// Transcript file kept beside the take's audio.
pub fn sidecar_path(wav: &Path) -> PathBuf {
    wav.with_extension("transcript.json")
}

/// Every saved transcript for the takes in the log (newest take first, as the log is).
pub fn load_saved(takes: &[TakeDto]) -> Vec<TranscriptReadyEvent> {
    takes
        .iter()
        .filter_map(|t| {
            let wav = PathBuf::from(t.file_path.as_deref()?);
            let json = std::fs::read_to_string(sidecar_path(&wav)).ok()?;
            let mut said: TranscriptReadyEvent = serde_json::from_str(&json).ok()?;
            time_the_words(&mut said, t, wav);
            Some(said)
        })
        .collect()
}

/// Give the words of an older transcript their timecode, at the frame rate of the take's file.
fn time_the_words(said: &mut TranscriptReadyEvent, t: &TakeDto, wav: PathBuf) {
    let words = || said.segments.iter().flat_map(|s| &s.words);
    if words().all(|w| w.timecode.is_some()) {
        return;
    }
    let Some(fps) = fps_of(&wav) else { return };
    let job = TranscribeJob::new(t, wav, fps);
    for w in said.segments.iter_mut().flat_map(|s| &mut s.words) {
        w.timecode = job.timecode_at(w.start_sec);
    }
}

#[tauri::command]
pub async fn load_take_transcripts(
    engine: State<'_, SharedEngine>,
) -> Result<Vec<TranscriptReadyEvent>, String> {
    let takes = engine
        .0
        .lock()
        .map(|g| g.state.takes.clone())
        .unwrap_or_default();
    // One small file per take: with a slow drive that is not for the window thread.
    tauri::async_runtime::spawn_blocking(move || load_saved(&takes))
        .await
        .map_err(|e| format!("load transcripts: {e}"))
}

/// Is there anything on this computer that can write down what was said?
#[tauri::command]
pub async fn speech_engine_ready() -> bool {
    tauri::async_runtime::spawn_blocking(|| {
        let dir = resolve_current_exe_paths(None, false).models_dir;
        whisper(&dir).is_some() || live_follow_pack_status(&dir).installed
    })
    .await
    .unwrap_or(false)
}

/// Write down a take that has no transcript yet.
#[tauri::command]
pub async fn transcribe_take(
    engine: State<'_, SharedEngine>,
    take_id: String,
) -> Result<(), String> {
    let shared = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || {
        let state = shared
            .lock()
            .map_err(|_| "the recorder does not answer".to_owned())?
            .state
            .clone();
        let fps = state
            .takes
            .iter()
            .find(|t| t.id == take_id)
            .and_then(|t| fps_of(Path::new(t.file_path.as_deref()?)));
        let job = TranscribeJob::for_take(&state, &take_id, fps)
            .ok_or("this take has its transcript already, or no file")?;
        if !job.wav.is_file() {
            return Err(format!("{} cannot be found", job.wav.display()));
        }
        enqueue(job, shared);
        Ok(())
    })
    .await
    .map_err(|e| format!("transcribe: {e}"))?
}

/// The frame rate a file was recorded at.
fn fps_of(wav: &Path) -> Option<String> {
    let speed = rr_bwf::read_metadata(wav).ok()?.ixml?.speed;
    let drop = speed.timecode_flag.as_deref() == Some("DF");
    let name = match speed.timecode_rate.as_str() {
        "24000/1001" => "23.976",
        "24/1" => "24",
        "25/1" => "25",
        "30000/1001" if drop => "29.97 DF",
        "30000/1001" => "29.97 NDF",
        "30/1" => "30",
        _ => return None,
    };
    Some(name.to_owned())
}

/// The `whisper-cli` program and an installed model. The app brings neither, so both must be there.
fn whisper(models_dir: &Path) -> Option<(PathBuf, WhisperModelStatus)> {
    let model = list_whisper_models(models_dir)
        .into_iter()
        .find(|m| m.installed)?;
    let name = format!("whisper-cli{}", std::env::consts::EXE_SUFFIX);
    let program = std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(&name))
        .find(|p| p.is_file())?;
    Some((program, model))
}

fn rolling(engine: &Mutex<DesktopEngine>) -> bool {
    !matches!(lock(engine).state.transport, UiTransportState::Idle)
}

/// Where the take is now. Its files move when it is given another roll.
fn find_again(job: &mut TranscribeJob, engine: &Mutex<DesktopEngine>) {
    if job.wav.is_file() {
        return;
    }
    let g = lock(engine);
    let take = g.state.takes.iter().find(|t| t.id == job.take_id);
    if let Some(file) = take.and_then(|t| t.file_path.as_deref()) {
        job.wav = PathBuf::from(file);
    }
}

fn worker(q: &Queue, engine: &Mutex<DesktopEngine>) {
    let mut rounds = Rounds::default();
    loop {
        rounds.run(engine, || next_job(q, engine));
        std::thread::sleep(rounds.rest());
    }
}

fn next_job(q: &Queue, engine: &Mutex<DesktopEngine>) {
    let mut job = {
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
    find_again(&mut job, engine);
    if sidecar_path(&job.wav).exists() {
        return; // queued twice
    }
    let tell = |state: &str, message: String| {
        crate::system::screen::tell(
            "transcript-status",
            &TranscriptStatusEvent {
                take_id: job.take_id.clone(),
                state: state.into(),
                message,
            },
        );
    };
    tell("working", String::new());
    // The screen is told also when it fails badly, or the take would stay at "working".
    let failed = || Outcome::Failed("it failed inside the app".into());
    match caught(|| transcribe(&job, engine)).unwrap_or_else(failed) {
        Outcome::Interrupted => {
            q.jobs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push_front(job);
        }
        Outcome::Done(Some(ev)) => {
            if let Ok(json) = serde_json::to_string(&ev) {
                find_again(&mut job, engine);
                let _ = std::fs::write(sidecar_path(&job.wav), json);
            }
            crate::system::screen::tell("transcript-ready", &ev);
        }
        Outcome::Done(None) => tell("none", String::new()),
        Outcome::Failed(e) => tell("failed", e),
    }
}

enum Outcome {
    /// `None` = nothing was said.
    Done(Option<TranscriptReadyEvent>),
    Failed(String),
    Interrupted,
}

fn transcribe(job: &TranscribeJob, engine: &Mutex<DesktopEngine>) -> Outcome {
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
fn ready(job: &TranscribeJob, model_id: &str, said: Vec<TranscriptSegment>) -> Outcome {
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

fn with_whisper(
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

    /// Whisper counts real seconds; at 23.976 the timecode falls behind them by 1.2 s in 20 min.
    #[test]
    fn a_line_20_minutes_in_has_the_timecode_of_the_file() {
        let mut job = TranscribeJob {
            wav: PathBuf::new(),
            take_id: String::new(),
            roll: String::new(),
            scene: String::new(),
            take: 1,
            tc_start: "10:00:00:00".into(),
            fps: "23.976".into(),
        };
        assert_eq!(job.timecode_at(1_201.2).as_deref(), Some("10:20:00:00"));
        assert_eq!(job.timecode_at(0.5).as_deref(), Some("10:00:00:11"));
        job.fps = "25".into();
        assert_eq!(job.timecode_at(1_200.0).as_deref(), Some("10:20:00:00"));
        job.tc_start = "23:59:59:00".into();
        assert_eq!(job.timecode_at(2.0).as_deref(), Some("00:00:01:00"));
    }

    #[test]
    fn every_new_take_gets_a_transcript_once() {
        let dir = std::env::temp_dir().join(format!("rr-tq-new-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let mut e = DesktopEngine::new();
        assert!(TranscribeJob::for_newest(&e.state).is_none());
        let mut take = crate::cart::seed::test_take();
        let wav = dir.join("14_T01.WAV");
        take.file_path = Some(wav.display().to_string());
        e.state.takes.insert(0, take);
        let job = TranscribeJob::for_newest(&e.state).expect("queued");
        assert_eq!(
            (job.wav.as_path(), job.fps),
            (wav.as_path(), e.state.fps.clone())
        );
        std::fs::write(sidecar_path(&wav), "{}").expect("transcript");
        assert!(TranscribeJob::for_newest(&e.state).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_take_that_went_to_another_roll_is_found_again() {
        let dir = std::env::temp_dir().join(format!("rr-tq-moved-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let mut e = DesktopEngine::new();
        let mut take = crate::cart::seed::test_take();
        take.file_path = Some(dir.join("old.WAV").display().to_string());
        e.state.takes.insert(0, take);
        let mut job = TranscribeJob::for_newest(&e.state).expect("queued");
        let new = dir.join("new.WAV");
        std::fs::write(&new, "").expect("file");
        e.state.takes[0].file_path = Some(new.display().to_string());
        find_again(&mut job, &Mutex::new(e));
        assert_eq!(job.wav, new);
        let _ = std::fs::remove_dir_all(&dir);
    }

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
            edit_owed: false,
            moving: None,
            new_name: None,
        };
        let got = load_saved(&[take]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].take_id, "t1");
    }

    /// Written before words had their own timecode: worked out at the frame rate of the file.
    #[test]
    fn words_of_an_older_transcript_get_the_timecode_of_the_file() {
        let dir = std::env::temp_dir().join(format!("rr-tq-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let wav = dir.join("14_T01.WAV");
        let fmt = rr_bwf::WavFormat::new(1, 48_000, rr_bwf::SampleFormat::Pcm24).expect("format");
        let mut ixml = rr_bwf::IxmlMetadata::default();
        ixml.speed.timecode_rate = "24000/1001".into();
        let cfg = rr_bwf::WriterConfig::new(fmt, rr_bwf::BextChunk::default(), ixml);
        let w = rr_bwf::BwfWriter::create(&wav, cfg).expect("wav");
        w.finalize().expect("closed");
        let old = r#"{"takeId":"t1","roll":"R","scene":"14","take":1,"text":"hi","modelId":"m",
            "segments":[{"startSec":0.0,"endSec":1202.0,"timecode":"10:00:00:00","text":"hi",
            "confidence":1.0,"words":[{"startSec":1201.2,"endSec":1201.5,"text":"hi"}]}]}"#;
        std::fs::write(sidecar_path(&wav), old).expect("transcript");
        let mut take = crate::cart::seed::test_take();
        take.file_path = Some(wav.display().to_string());
        take.tc_start = "10:00:00:00".into();
        let got = load_saved(&[take]);
        let _ = std::fs::remove_dir_all(&dir);
        let tc = got[0].segments[0].words[0].timecode.as_deref();
        assert_eq!(tc, Some("10:20:00:00"));
    }
}
