//! Real `cpal` audio output playback for recorded BWF `.WAV` takes and 1 kHz reference tone.

mod worker;
use worker::{
    play_until_stopped, resample, run_take_playback_worker, to_phones, READ_BLOCK_FRAMES,
};

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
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
use rr_bwf::BwfReader;
use serde::{Deserialize, Serialize};

const TONE_FREQ_HZ: f64 = 1000.0;
const TONE_AMPLITUDE: f32 = 0.1; // -20 dBFS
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

#[cfg(test)]
#[path = "playback_bridge_tests.rs"]
mod tests;
