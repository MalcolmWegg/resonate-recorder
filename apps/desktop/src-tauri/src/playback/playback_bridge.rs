//! Real `cpal` audio output playback for recorded BWF `.WAV` takes and 1 kHz reference tone.

use std::collections::VecDeque;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::audio::audio_io::{
    find_device, open_out_stream, open_timeout, Need, OpenDevice, Stream, NONE_DEVICE_ID,
};
use crate::audio::bus_matrix_types::OutputMatrixStateDto;
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::TrackDto;
use crate::playback::play_mix::PlayMix;
use crate::playback::play_out::{ways_of_take, PlayTo, TakeWays, TakesTo};
use cpal::traits::HostTrait;
use rr_bwf::{BwfReader, TrackFunction};
use serde::{Deserialize, Serialize};

const TONE_FREQ_HZ: f64 = 1000.0;
const TONE_AMPLITUDE: f32 = 0.1; // -20 dBFS
const READ_BLOCK_FRAMES: usize = 2048;
/// Its name among what plays on the cart's outputs.
const TAKE: &str = "take";
/// By then a take that was stopped is silent.
const FADED: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackStatusDto {
    pub playing: bool,
    pub file_path: Option<String>,
    pub offset_secs: f64,
    pub duration_secs: f64,
    pub message: String,
}

/// Manages active take playback and 1 kHz tone output streams via `cpal`.
pub struct AudioPlaybackEngine {
    stop_playback_tx: Option<Sender<()>>,
    stop_tone_tx: Option<Sender<()>>,
    /// Counts starts and stops, so a take that starts late cannot undo a newer choice.
    turn: u64,
    /// Why the tone that was switched on does not sound.
    tone_problem: Option<Receiver<String>>,
}

/// A take that plays. It stops when `stop_tx` is used or dropped.
pub struct StartedTake {
    pub status: PlaybackStatusDto,
    stop_tx: Sender<()>,
}

impl Default for AudioPlaybackEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioPlaybackEngine {
    pub fn new() -> Self {
        Self {
            stop_playback_tx: None,
            stop_tone_tx: None,
            turn: 0,
            tone_problem: None,
        }
    }

    pub fn stop_playback(&mut self) {
        if let Some(tx) = self.stop_playback_tx.take() {
            let _ = tx.send(());
        }
        self.turn += 1;
    }

    /// Stop what plays, to make way for another take.
    pub fn next_turn(&mut self) -> u64 {
        self.stop_playback();
        self.turn
    }

    /// Keep a take that was started for `turn`. If STOP, REC or another take came first it is
    /// dropped, which stops it.
    pub fn install(&mut self, turn: u64, mut take: StartedTake) -> PlaybackStatusDto {
        if turn == self.turn {
            self.stop_playback_tx = Some(take.stop_tx);
        } else {
            take.status.playing = false;
            take.status.message.clear();
        }
        take.status
    }

    /// Why the tone does not sound (told once).
    pub fn tone_problem(&self) -> Option<String> {
        self.tone_problem.as_ref()?.try_recv().ok()
    }

    pub fn stop_tone(&mut self) {
        if let Some(tx) = self.stop_tone_tx.take() {
            let _ = tx.send(());
        }
    }

    /// Start or stop a live 1 kHz `-20 dBFS` reference sine tone on the selected output device.
    pub fn set_tone_active(&mut self, active: bool, output_device_id: &str) {
        self.stop_tone();
        self.tone_problem = None;
        if !active {
            return;
        }
        let target = output_device_id.to_owned();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (problem_tx, problem_rx) = mpsc::channel::<String>();
        self.tone_problem = Some(problem_rx);
        crate::system::stay_alive::start("tone", move || {
            // A device that failed or was started again gets the tone once more.
            loop {
                let lost = Arc::new(AtomicBool::new(false));
                match open_tone(&target, &lost) {
                    Ok(_tone) => play_until_stopped(&stop_rx, &lost),
                    Err(e) => {
                        let _ = problem_tx.send(e);
                        return;
                    }
                }
                if !lost.load(Ordering::Relaxed) {
                    return;
                }
            }
        });
        self.stop_tone_tx = Some(stop_tx);
    }
}

/// Play a take while the engine keeps running: finding the file and the output can take
/// seconds, and timecode, meters and REC must not wait for that.
pub fn play_take(
    shared: &Mutex<DesktopEngine>,
    file_path: &str,
    offset_secs: f64,
    solo_track: Option<usize>,
) -> Result<PlaybackStatusDto, String> {
    let lock = || shared.lock().map_err(|_| "engine lock poisoned".to_owned());
    let (turn, output, cart) = {
        let mut g = lock()?;
        let (turn, output) = g.prepare_playback()?;
        let cart = CartOutputs {
            out: g.audio_out.snapshot(),
            to: g.audio_out.play_to.clone(),
            tracks: g.state.tracks.clone(),
            mix: Arc::clone(&g.audio_out.play),
        };
        (turn, output, cart)
    };
    let take = match cart.start_take(file_path, offset_secs, solo_track)? {
        Some(take) => take,
        None => start_take(file_path, offset_secs, &output, solo_track)?,
    };
    Ok(lock()?.playback.install(turn, take))
}

/// The outputs of the cart as they are when PLAY is pressed.
struct CartOutputs {
    out: OutputMatrixStateDto,
    to: PlayTo,
    tracks: Vec<TrackDto>,
    mix: Arc<Mutex<PlayMix>>,
}

impl CartOutputs {
    /// Play the take together with the buses of HW OUT. `None` = it goes to the headphones.
    fn start_take(
        &self,
        file_path: &str,
        offset_secs: f64,
        solo: Option<usize>,
    ) -> Result<Option<StartedTake>, String> {
        if self.to.takes == TakesTo::Headphones {
            return Ok(None);
        }
        let mut reader = open_take(file_path)?;
        let meta = reader.metadata();
        let file = (usize::from(meta.format.channels), meta.ixml.as_ref());
        let Some(ways) = ways_of_take(&self.to, &self.out, &self.tracks, file, solo)? else {
            return Ok(None);
        };
        let duration_secs = meta.duration_secs();
        let offset_secs = offset_secs.clamp(0.0, duration_secs.max(0.0));
        let src_sr = meta.format.sample_rate.max(8_000);
        let src_ch = usize::from(meta.format.channels);
        let out_ch = usize::from(self.out.output_channels);
        let out_sr = self.out.sample_rate.max(8_000);
        reader
            .seek_frame((offset_secs * f64::from(src_sr)) as u64)
            .map_err(|e| format!("this take cannot be played from here: {e}"))?;
        let label = ways.label.clone();
        let (pcm_tx, pcm_rx) = mpsc::sync_channel::<Vec<f32>>(16);
        std::thread::spawn(move || {
            crate::system::fast_thread::for_disk();
            let mut raw = Vec::<f32>::new();
            loop {
                raw.clear();
                match reader.read_frames_f32(READ_BLOCK_FRAMES, &mut raw) {
                    Ok(n) if n > 0 => {}
                    _ => break,
                }
                let spread = spread(&raw, src_ch, &ways, out_ch);
                // Nobody listens any more after STOP.
                if pcm_tx
                    .send(resample(spread, out_ch, src_sr, out_sr))
                    .is_err()
                {
                    break;
                }
            }
        });
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let ended = Arc::new(AtomicBool::new(false));
        let mix = Arc::clone(&self.mix);
        let lost = || "playback has stopped".to_owned();
        mix.lock()
            .map_err(|_| lost())?
            .stream(TAKE, pcm_rx, Arc::clone(&ended));
        std::thread::spawn(move || {
            play_until_stopped(&stop_rx, &ended);
            if ended.load(Ordering::Relaxed) {
                return;
            }
            if let Ok(mut m) = mix.lock() {
                m.stop_stream(&ended);
            }
            // Or the file would stay open, and its drive could not be ejected.
            std::thread::sleep(FADED);
            if let Ok(mut m) = mix.lock() {
                m.drop_stream(&ended);
            }
        });
        Ok(Some(StartedTake {
            status: PlaybackStatusDto {
                playing: true,
                file_path: Some(file_path.to_owned()),
                offset_secs,
                duration_secs,
                message: format!("Playing on {label}"),
            },
            stop_tx,
        }))
    }
}

fn open_take(file_path: &str) -> Result<BwfReader<BufReader<File>>, String> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Err(format!("Take WAV file not found on disk: {file_path}"));
    }
    BwfReader::open(path).map_err(|e| format!("Failed to open WAV: {e}"))
}

/// The channels of a take on the outputs they go to.
fn spread(src: &[f32], src_ch: usize, take: &TakeWays, out_ch: usize) -> Vec<f32> {
    let mut out = vec![0.0; src.len() / src_ch.max(1) * out_ch];
    let frames = src.chunks_exact(src_ch.max(1));
    for (from, to) in frames.zip(out.chunks_exact_mut(out_ch.max(1))) {
        for (channel, output) in &take.ways {
            if let (Some(s), Some(o)) = (from.get(*channel), to.get_mut(*output)) {
                *o += s * take.gain;
            }
        }
    }
    out
}

/// Stream and play a real recorded BWF `.WAV` file from `offset_secs` through `cpal`.
fn start_take(
    file_path: &str,
    offset_secs: f64,
    output_device_id: &str,
    solo_track: Option<usize>,
) -> Result<StartedTake, String> {
    let duration_secs = open_take(file_path)?.metadata().duration_secs();
    let clamped_offset = offset_secs.clamp(0.0, duration_secs.max(0.0));

    let (path_owned, target_dev) = (file_path.to_owned(), output_device_id.to_owned());
    let (ready_tx, ready_rx) = mpsc::channel::<Result<String, String>>();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();

    std::thread::spawn(move || {
        run_take_playback_worker(
            &path_owned,
            clamped_offset,
            &target_dev,
            solo_track,
            ready_tx,
            stop_rx,
        );
    });

    match ready_rx.recv_timeout(open_timeout(output_device_id)) {
        Ok(Ok(device_label)) => Ok(StartedTake {
            status: PlaybackStatusDto {
                playing: true,
                file_path: Some(file_path.to_owned()),
                offset_secs: clamped_offset,
                duration_secs,
                message: format!("Playing on {device_label}"),
            },
            stop_tx,
        }),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("Timed out starting audio playback output stream".into()),
    }
}

/// The device picks its own rate; takes are converted to it. `lost` is set when it fails.
fn open_player(
    dev: &OpenDevice,
    cfg: &cpal::SupportedStreamConfig,
    lost: &Arc<AtomicBool>,
    mut fill: impl FnMut(&mut [f32]) + Send + 'static,
) -> Result<Stream, String> {
    let lost = Arc::clone(lost);
    let failed = move |err: &str| {
        if !lost.swap(true, Ordering::Relaxed) {
            crate::system::error_log::note_error("audio output for playback", err);
        }
    };
    open_out_stream(dev, cfg, move |out, _| fill(out), failed)
}

/// The stream closes before its device.
fn open_tone(output_id: &str, lost: &Arc<AtomicBool>) -> Result<(Stream, OpenDevice), String> {
    let dev = resolve_output_device(output_id)?;
    let cfg = dev.default_config(false)?;
    let ch = usize::from(cfg.channels()).max(1);
    let step =
        2.0 * std::f64::consts::PI * TONE_FREQ_HZ / f64::from(cfg.sample_rate().0.max(8_000));
    let mut phase = 0.0_f64;
    let stream = open_player(&dev, &cfg, lost, move |buf| {
        for frame in buf.chunks_mut(ch) {
            let s = (phase.sin() as f32) * TONE_AMPLITUDE;
            phase = (phase + step) % (2.0 * std::f64::consts::PI);
            to_phones(frame, s, s);
        }
    })?;
    Ok((stream, dev))
}

/// The chosen output, or the system default while none is chosen. A chosen one that is missing
/// is an error: a take must not suddenly play from the laptop's speakers on set.
fn resolve_output_device(output_id: &str) -> Result<OpenDevice, String> {
    if !output_id.is_empty() && output_id != NONE_DEVICE_ID {
        return find_device(output_id, false, Need::default());
    }
    cpal::default_host()
        .default_output_device()
        .map(Into::into)
        .ok_or_else(|| "No audio output device available".to_owned())
}

/// Until the sound is stopped, whoever could stop it is gone, or it is over or fails.
fn play_until_stopped(stop: &Receiver<()>, done: &AtomicBool) {
    while stop.recv_timeout(Duration::from_millis(40)) == Err(RecvTimeoutError::Timeout) {
        if done.load(Ordering::Relaxed) {
            break;
        }
    }
}

/// Put one stereo frame on OUT 1/2 (the headphones). The other outputs of an interface carry
/// mix, IFB and LTC, so they stay silent.
fn to_phones(frame: &mut [f32], l: f32, r: f32) {
    frame.fill(0.0);
    match frame {
        [one] => *one = 0.5 * (l + r),
        [left, right, ..] => (*left, *right) = (l, r),
        [] => {}
    }
}

/// For a take without a mix: every track at the same level, in the middle. Returns the length.
fn fold_to_mono(raw: &mut [f32], channels: usize) -> usize {
    let frames = raw.len() / channels.max(1);
    for i in 0..frames {
        let all: f32 = raw[i * channels..(i + 1) * channels].iter().sum();
        raw[i] = all / channels as f32;
    }
    frames
}

fn run_take_playback_worker(
    file_path: &str,
    offset_secs: f64,
    output_device_id: &str,
    solo_track: Option<usize>,
    ready_tx: Sender<Result<String, String>>,
    stop_rx: Receiver<()>,
) {
    let dev = match resolve_output_device(output_device_id) {
        Ok(d) => d,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };
    let device_label = dev.name().unwrap_or_else(|| "Default Output".into());
    let cfg = match dev.default_config(false) {
        Ok(c) => c,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };
    let (out_ch, out_sr) = (cfg.channels() as usize, cfg.sample_rate().0.max(8_000));

    let mut reader = match BwfReader::open(file_path) {
        Ok(r) => r,
        Err(e) => {
            let _ = ready_tx.send(Err(format!("Failed to open WAV: {e}")));
            return;
        }
    };
    let src_sr = reader.metadata().format.sample_rate.max(8_000);
    let src_ch = reader.metadata().format.channels as usize;
    let is_mix = |at: u16| {
        reader.metadata().ixml.as_ref().is_some_and(|x| {
            x.tracks
                .iter()
                .any(|t| t.interleave_index == at && t.function == TrackFunction::Mix)
        })
    };
    let fold = solo_track.is_none() && !(is_mix(1) && is_mix(2));
    let _ = reader.seek_frame((offset_secs * f64::from(src_sr)) as u64);

    let (pcm_tx, pcm_rx) = mpsc::sync_channel::<Vec<f32>>(16);
    let feeder_stop = Arc::new(AtomicBool::new(false));
    let feeder_stop_cb = Arc::clone(&feeder_stop);
    let feeder = std::thread::spawn(move || {
        crate::system::fast_thread::for_disk();
        let mut raw = Vec::<f32>::new();
        while !feeder_stop_cb.load(Ordering::Relaxed) {
            raw.clear();
            let frames = match reader.read_frames_f32(READ_BLOCK_FRAMES, &mut raw) {
                Ok(n) if n > 0 => n,
                _ => break,
            };
            let (len, ch) = if fold {
                (fold_to_mono(&mut raw[..frames * src_ch], src_ch), 1)
            } else {
                (frames * src_ch, src_ch)
            };
            let mixed = mix_and_resample(&raw[..len], ch, src_sr, out_ch, out_sr, solo_track);
            if pcm_tx.send(mixed).is_err() {
                break;
            }
        }
    });

    let done_flag = Arc::new(AtomicBool::new(false));
    let done_cb = Arc::clone(&done_flag);
    let mut queue = VecDeque::<f32>::new();
    let stream = match open_player(&dev, &cfg, &done_flag, move |out| {
        fill_output_f32(out, &pcm_rx, &mut queue, &done_cb);
    }) {
        Ok(s) => s,
        Err(e) => {
            feeder_stop.store(true, Ordering::Relaxed);
            let _ = ready_tx.send(Err(e));
            return;
        }
    };
    let _ = ready_tx.send(Ok(device_label));
    play_until_stopped(&stop_rx, &done_flag);

    feeder_stop.store(true, Ordering::Relaxed);
    drop(stream);
    let _ = feeder.join();
}

fn fill_output_f32(
    out: &mut [f32],
    pcm_rx: &Receiver<Vec<f32>>,
    queue: &mut VecDeque<f32>,
    done: &AtomicBool,
) {
    while queue.len() < out.len() {
        match pcm_rx.try_recv() {
            Ok(block) => queue.extend(block),
            Err(mpsc::TryRecvError::Empty) => break,
            Err(mpsc::TryRecvError::Disconnected) => {
                if queue.is_empty() {
                    done.store(true, Ordering::Relaxed);
                }
                break;
            }
        }
    }
    for sample in out.iter_mut() {
        *sample = queue.pop_front().unwrap_or(0.0);
    }
}

/// Downmix (or ISO solo) interleaved multi-channel source frames to `out_ch` and resample linearly.
fn mix_and_resample(
    src: &[f32],
    src_ch: usize,
    src_sr: u32,
    out_ch: usize,
    out_sr: u32,
    solo_track: Option<usize>,
) -> Vec<f32> {
    if src_ch == 0 || out_ch == 0 || src.len() < src_ch {
        return Vec::new();
    }
    let in_frames = src.len() / src_ch;
    let mut mixed = Vec::<f32>::with_capacity(in_frames * out_ch);
    for frame in src.chunks_exact(src_ch) {
        let (l, r) = if let Some(iso) = solo_track {
            let s = frame.get(iso).copied().unwrap_or(0.0);
            (s, s)
        } else if src_ch == 1 {
            (frame[0], frame[0])
        } else {
            (frame[0], frame[1])
        };
        let at = mixed.len();
        mixed.resize(at + out_ch, 0.0);
        to_phones(&mut mixed[at..], l.clamp(-1.0, 1.0), r.clamp(-1.0, 1.0));
    }
    resample(mixed, out_ch, src_sr, out_sr)
}

/// Frames for `out_ch` outputs, from the rate of the take to that of the outputs.
fn resample(mixed: Vec<f32>, out_ch: usize, src_sr: u32, out_sr: u32) -> Vec<f32> {
    let in_frames = mixed.len() / out_ch.max(1);
    if src_sr == out_sr || in_frames < 2 {
        return mixed;
    }
    let ratio = f64::from(src_sr) / f64::from(out_sr);
    let out_frames = ((in_frames as f64) / ratio).round().max(1.0) as usize;
    let mut resampled = Vec::with_capacity(out_frames * out_ch);
    for of in 0..out_frames {
        let pos = of as f64 * ratio;
        let idx0 = (pos.floor() as usize).min(in_frames - 1);
        let idx1 = (idx0 + 1).min(in_frames - 1);
        let frac = (pos - idx0 as f64) as f32;
        for c in 0..out_ch {
            let a = mixed[idx0 * out_ch + c];
            let b = mixed[idx1 * out_ch + c];
            resampled.push(a + (b - a) * frac);
        }
    }
    resampled
}

#[cfg(test)]
#[path = "playback_bridge_tests.rs"]
mod tests;
