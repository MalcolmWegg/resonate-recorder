//! Live script-follow worker: listens to the program mix while the sides are open and
//! emits `script-follow` events with the line the actors are on.
//!
//! Real-time safety:
//! - Audio comes from the capture worker's rolling tap (`LiveDspTap`), never from the
//!   driver callback. Only frames captured since the last read are copied (≤ 100 ms).
//! - The mix is rebuilt here from the raw inputs with the same MIX sends, faders and mutes
//!   as the hardware MIX bus, so the output callback is untouched.
//! - The thread runs at the lowest scheduling priority, uses one recogniser thread, and
//!   stops feeding the recogniser for 30 s whenever the capture path drops samples.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rr_intelligence::{ScriptFollower, ScriptLine};
use rr_storage::LiveFollowPackStatus;
use serde::Serialize;

use crate::audio::bus_matrix_types::OutputMatrixStateDto;
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::{FullStateDto, TrackDto};
use crate::script::live_follow::ffi::{ModelFiles, Recognizer};

/// Words in an unmatched utterance before the listener says the scene looks wrong.
const MISMATCH_WORDS: usize = 6;
const TICK: Duration = Duration::from_millis(100);
const SPEC_REFRESH: Duration = Duration::from_secs(1);
const DROPOUT_BACKOFF: Duration = Duration::from_secs(30);
/// Below this (-66 dBFS) for `SILENT_FOR` nobody is talking into the mix.
const SILENT_PEAK: f32 = 0.0005;
const SILENT_FOR: Duration = Duration::from_secs(8);

/// Payload of the `script-follow` event.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScriptFollowEvent {
    /// listening | following | paused | error | stopped
    pub state: String,
    pub scene: String,
    pub element_id: Option<String>,
    pub line_index: Option<usize>,
    pub word_index: Option<usize>,
    pub confidence: f32,
    pub heard: String,
    pub message: Option<String>,
}

/// One input feeding the program mix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MixTap {
    pub source: usize,
    pub gain: f32,
}

fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Inputs that reach MIX L/R: patched, unmuted tracks with their MIX send on, at fader gain.
/// Falls back to every patched armed track when nothing is sent to the mix. The input the
/// timecode comes in on is left out on every track: next to it no word can be understood.
pub fn mix_taps(state: &FullStateDto, out: &OutputMatrixStateDto) -> Vec<MixTap> {
    let master = db_to_lin(out.master_mix_db);
    let timecode = state
        .tracks
        .iter()
        .find(|t| t.ltc_channel)
        .and_then(|t| t.input_source);
    let speech = |t: &TrackDto| !t.ltc_channel && !t.slate && t.input_source != timecode;
    let mut taps: Vec<MixTap> = state
        .tracks
        .iter()
        .filter(|t| !t.mute && speech(t))
        .filter_map(|t| {
            let src = t.input_source?;
            let send = out.track_sends.iter().find(|s| s.index == t.index);
            match send {
                Some(s) if !s.send_mix || s.mute => None,
                Some(s) => Some(MixTap {
                    source: src,
                    gain: db_to_lin(s.fader_db) * master,
                }),
                None => Some(MixTap {
                    source: src,
                    gain: master,
                }),
            }
        })
        .collect();
    if taps.is_empty() {
        taps = state
            .tracks
            .iter()
            .filter(|t| t.armed && speech(t))
            .filter_map(|t| t.input_source.map(|source| MixTap { source, gain: 1.0 }))
            .collect();
    }
    taps
}

/// Sum interleaved frames through `taps` into mono.
pub fn mixdown(interleaved: &[f32], channels: usize, taps: &[MixTap], out: &mut Vec<f32>) {
    out.clear();
    let ch = channels.max(1);
    for frame in interleaved.chunks_exact(ch) {
        let s: f32 = taps
            .iter()
            .filter_map(|t| frame.get(t.source).map(|x| x * t.gain))
            .sum();
        out.push(s.clamp(-1.0, 1.0));
    }
}

/// Run the calling thread below normal priority so audio and UI always win.
pub(crate) fn lower_thread_priority() {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: plain syscalls on the calling thread; a failure leaves the priority as is.
        unsafe {
            let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
            libc::setpriority(libc::PRIO_PROCESS, tid, 19);
        }
    }
    #[cfg(target_os = "macos")]
    {
        // SAFETY: sets the QoS class of the calling thread only.
        unsafe {
            libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_BACKGROUND, 0);
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_IDLE,
        };
        // SAFETY: GetCurrentThread returns a pseudo-handle valid on this thread.
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_IDLE);
        }
    }
}

/// Handle to a running listener; dropping it stops the thread.
pub struct LiveFollowWorker {
    stop: Arc<AtomicBool>,
    new_take: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Drop for LiveFollowWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

struct Ctx {
    shared: Arc<Mutex<DesktopEngine>>,
    scene: String,
}

impl Ctx {
    fn emit(
        &self,
        state: &str,
        pos: Option<&rr_intelligence::FollowPosition>,
        heard: &str,
        msg: Option<String>,
    ) {
        crate::system::screen::tell(
            "script-follow",
            &ScriptFollowEvent {
                state: state.into(),
                scene: self.scene.clone(),
                element_id: pos.map(|p| p.element_id.clone()),
                line_index: pos.map(|p| p.line_index),
                word_index: pos.map(|p| p.word_index),
                confidence: pos.map_or(0.0, |p| p.confidence),
                heard: heard.into(),
                message: msg,
            },
        );
    }
}

impl LiveFollowWorker {
    /// `before` ends first. It may be loading its model for seconds, so this is not waited for
    /// here, on the thread of the window.
    pub fn start(
        before: Option<Self>,
        shared: Arc<Mutex<DesktopEngine>>,
        scene: String,
        lines: Vec<ScriptLine>,
        pack: LiveFollowPackStatus,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let new_take = Arc::new(AtomicBool::new(false));
        let flags = Flags {
            stop: Arc::clone(&stop),
            new_take: Arc::clone(&new_take),
        };
        let ctx = Ctx { shared, scene };
        let join = std::thread::Builder::new()
            .name("rr-live-follow".into())
            .spawn(move || {
                drop(before);
                run(ctx, lines, pack, flags);
            })
            .ok();
        Self {
            stop,
            new_take,
            join,
        }
    }

    /// It ends as soon as it can. Nobody waits for it.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// A take started: forget the position (a pickup or "back to one" may start anywhere)
    /// but keep listening, so no audio around the REC press is lost.
    pub fn new_take(&self) {
        self.new_take.store(true, Ordering::Relaxed);
    }
}

struct Flags {
    stop: Arc<AtomicBool>,
    new_take: Arc<AtomicBool>,
}

fn run(ctx: Ctx, lines: Vec<ScriptLine>, pack: LiveFollowPackStatus, flags: Flags) {
    lower_thread_priority();
    let model = ModelFiles {
        encoder: pack.model_file("encoder.int8.onnx"),
        decoder: pack.model_file("decoder.int8.onnx"),
        joiner: pack.model_file("joiner.int8.onnx"),
        tokens: pack.model_file("tokens.txt"),
    };
    let mut rec = match Recognizer::open(&pack.libs, &model, &pack.version) {
        Ok(r) => r,
        Err(e) => {
            ctx.emit("error", None, "", Some(e));
            return;
        }
    };
    let mut follower = ScriptFollower::new(&ctx.scene, lines);
    ctx.emit("listening", None, "", None);

    let mut taps: Vec<MixTap> = Vec::new();
    let mut tap = None;
    let mut health = None;
    let mut last_spec: Option<Instant> = None;
    let mut last_abs: Option<u64> = None;
    let mut last_dropped = 0u64;
    let mut paused_until: Option<Instant> = None;
    let mut last_text = String::new();
    let mut last_emitted: Option<(String, usize)> = None;
    let mut mono = Vec::new();
    let mut utterance_matched = false;
    let mut last_sound = Instant::now();
    let mut told_silent = false;

    while !flags.stop.load(Ordering::Relaxed) {
        std::thread::sleep(TICK);
        if flags.new_take.swap(false, Ordering::Relaxed) {
            follower.reset();
            utterance_matched = false;
            last_emitted = None;
            last_text.clear();
        }
        if last_spec.is_none_or(|t| t.elapsed() >= SPEC_REFRESH) {
            last_spec = Some(Instant::now());
            if let Ok(g) = ctx.shared.lock() {
                taps = mix_taps(&g.state, &g.audio_out.snapshot());
                tap = Some(Arc::clone(&g.audio.live_dsp));
                health = Some(Arc::clone(&g.audio.health));
            }
        }
        let Some(live) = tap.as_ref() else { continue };

        // Back off whenever the capture path loses samples.
        if let Some(h) = health.as_ref() {
            let dropped = h.dropped_samples.load(Ordering::Relaxed);
            if dropped > last_dropped {
                if paused_until.is_none() {
                    ctx.emit(
                        "paused",
                        None,
                        "",
                        Some("audio dropout - live follow paused".into()),
                    );
                }
                paused_until = Instant::now().checked_add(DROPOUT_BACKOFF);
            }
            last_dropped = dropped;
        }
        let since = last_abs.unwrap_or_else(|| live.abs_frames());
        let (data, ch, sr, abs) = live.snapshot_since(since, 48_000);
        last_abs = Some(abs);
        if let Some(until) = paused_until {
            if Instant::now() < until {
                continue;
            }
            paused_until = None;
            follower.end_utterance();
            rec.reset();
            ctx.emit("listening", follower.position().as_ref(), "", None);
        }
        mixdown(&data, ch, &taps, &mut mono);
        if mono.iter().any(|s| s.abs() > SILENT_PEAK) {
            last_sound = Instant::now();
            if std::mem::take(&mut told_silent) {
                ctx.emit("listening", follower.position().as_ref(), "", None);
            }
        } else if !told_silent && last_sound.elapsed() >= SILENT_FOR {
            told_silent = true;
            let msg = "No sound in the mix: check the inputs and the MIX sends";
            ctx.emit(
                "listening",
                follower.position().as_ref(),
                "",
                Some(msg.into()),
            );
        }
        if data.is_empty() {
            continue;
        }
        rec.accept(sr, &mono);

        let text = rec.text();
        if text != last_text {
            if let Some(pos) = follower.feed_partial(&text) {
                utterance_matched = true;
                let key = (pos.element_id.clone(), pos.word_index);
                if last_emitted.as_ref() != Some(&key) {
                    ctx.emit("following", Some(&pos), &text, None);
                    last_emitted = Some(key);
                }
            }
            last_text = text;
        }
        if rec.is_endpoint() {
            if !utterance_matched
                && rr_intelligence::spoken_words(&last_text).len() >= MISMATCH_WORDS
            {
                let msg = format!(
                    "Hearing lines that are not in this script (scene {} is up)",
                    ctx.scene
                );
                ctx.emit(
                    "listening",
                    follower.position().as_ref(),
                    &last_text,
                    Some(msg),
                );
            }
            utterance_matched = false;
            follower.end_utterance();
            rec.reset();
            last_text.clear();
        }
    }
    ctx.emit("stopped", follower.position().as_ref(), "", None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_does_not_wait_for_a_listener_that_is_loading() {
        let ended = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&ended);
        let loading = LiveFollowWorker {
            stop: Arc::default(),
            new_take: Arc::default(),
            join: Some(std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(1));
                done.store(true, Ordering::Relaxed);
            })),
        };
        let engine = Arc::new(Mutex::new(DesktopEngine::new()));
        let nowhere = std::env::temp_dir().join("rr-no-live-follow-here");
        let pack = rr_storage::live_follow_pack_status(&nowhere);
        let began = std::time::Instant::now();
        let next = LiveFollowWorker::start(Some(loading), engine, "1".into(), Vec::new(), pack);
        next.stop();
        assert!(began.elapsed() < Duration::from_millis(500), "it hangs");
        drop(next);
        assert!(ended.load(Ordering::Relaxed), "two at the same time");
    }

    #[test]
    fn mixdown_sums_selected_inputs_with_gain() {
        let taps = [
            MixTap {
                source: 0,
                gain: 0.5,
            },
            MixTap {
                source: 2,
                gain: 1.0,
            },
        ];
        let mut out = Vec::new();
        mixdown(&[0.2, 0.9, 0.4, 1.0, 0.9, 0.8], 3, &taps, &mut out);
        assert_eq!(out.len(), 2);
        assert!((out[0] - 0.5).abs() < 1e-6);
        assert!((out[1] - 1.0).abs() < 1e-6, "clamped");
    }

    /// Every input goes to the track of the same number unless somebody changes it, so a
    /// timecode box on input 2 is on track 2 as well as on the timecode track.
    #[test]
    fn the_timecode_input_is_never_listened_to() {
        let mut state = DesktopEngine::new().state;
        let out = crate::audio::audio_output::LiveAudioOutput::new(state.tracks.len()).snapshot();
        for t in &mut state.tracks {
            t.mute = false;
            t.input_source = (t.index < 2).then_some(t.index);
        }
        let ltc = state.tracks.iter().position(|t| t.ltc_channel).unwrap();
        state.tracks[ltc].input_source = Some(1);
        let heard: Vec<usize> = mix_taps(&state, &out).iter().map(|t| t.source).collect();
        assert_eq!(heard, [0]);
    }
}
