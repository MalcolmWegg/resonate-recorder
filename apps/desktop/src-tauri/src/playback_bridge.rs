//! Real `cpal` audio output playback for recorded BWF `.WAV` takes and 1 kHz reference tone.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

use crate::audio_io::{find_device, OpenDevice};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rr_bwf::BwfReader;
use serde::{Deserialize, Serialize};

const TONE_FREQ_HZ: f64 = 1000.0;
const TONE_AMPLITUDE: f32 = 0.1; // -20 dBFS
const READ_BLOCK_FRAMES: usize = 2048;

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
    is_playing: Arc<AtomicBool>,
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
            is_playing: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn stop_playback(&mut self) {
        if let Some(tx) = self.stop_playback_tx.take() {
            let _ = tx.send(());
        }
        self.is_playing.store(false, Ordering::Relaxed);
    }

    pub fn stop_tone(&mut self) {
        if let Some(tx) = self.stop_tone_tx.take() {
            let _ = tx.send(());
        }
    }

    /// Start or stop a live 1 kHz `-20 dBFS` reference sine tone on the selected output device.
    pub fn set_tone_active(&mut self, active: bool, output_device_id: &str) {
        self.stop_tone();
        if !active {
            return;
        }
        let target = output_device_id.to_owned();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            let Some(dev) = resolve_output_device(&target) else {
                return;
            };
            let Ok(cfg) = dev.default_output_config() else {
                return;
            };
            let ch = cfg.channels() as usize;
            let sr = f64::from(cfg.sample_rate().0.max(8_000));
            let stream_cfg: cpal::StreamConfig = cfg.clone().into();
            let mut phase = 0.0_f64;
            let step = 2.0 * std::f64::consts::PI * TONE_FREQ_HZ / sr;
            let fill = move |buf: &mut [f32]| {
                for frame in buf.chunks_mut(ch) {
                    let s = (phase.sin() as f32) * TONE_AMPLITUDE;
                    phase = (phase + step) % (2.0 * std::f64::consts::PI);
                    frame.fill(s);
                }
            };
            if let Ok(stream) =
                build_f32_adapter_stream(&dev, &stream_cfg, cfg.sample_format(), fill)
            {
                if stream.play().is_ok() {
                    let _ = stop_rx.recv();
                }
            }
        });
        self.stop_tone_tx = Some(stop_tx);
    }

    /// Stream and play a real recorded BWF `.WAV` file from `offset_secs` through `cpal`.
    pub fn play_take(
        &mut self,
        file_path: &str,
        offset_secs: f64,
        output_device_id: &str,
        solo_track: Option<usize>,
    ) -> Result<PlaybackStatusDto, String> {
        self.stop_playback();
        let path = Path::new(file_path);
        if !path.exists() {
            return Err(format!("Take WAV file not found on disk: {file_path}"));
        }
        let probe = BwfReader::open(path).map_err(|e| format!("Failed to open WAV: {e}"))?;
        let duration_secs = probe.metadata().duration_secs();
        let clamped_offset = offset_secs.clamp(0.0, duration_secs.max(0.0));
        drop(probe);

        let (path_owned, target_dev) = (file_path.to_owned(), output_device_id.to_owned());
        let playing_flag = Arc::clone(&self.is_playing);
        let (ready_tx, ready_rx) = mpsc::channel::<Result<String, String>>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();

        std::thread::spawn(move || {
            run_take_playback_worker(
                &path_owned,
                clamped_offset,
                &target_dev,
                solo_track,
                playing_flag,
                ready_tx,
                stop_rx,
            );
        });

        match ready_rx.recv_timeout(std::time::Duration::from_secs(3)) {
            Ok(Ok(device_label)) => {
                self.stop_playback_tx = Some(stop_tx);
                self.is_playing.store(true, Ordering::Relaxed);
                Ok(PlaybackStatusDto {
                    playing: true,
                    file_path: Some(file_path.to_owned()),
                    offset_secs: clamped_offset,
                    duration_secs,
                    message: format!("Playing on {device_label}"),
                })
            }
            Ok(Err(e)) => Err(e),
            Err(_) => Err("Timed out starting audio playback output stream".into()),
        }
    }
}

fn build_f32_adapter_stream<F>(
    dev: &cpal::Device,
    stream_cfg: &cpal::StreamConfig,
    fmt: cpal::SampleFormat,
    mut fill_f32: F,
) -> Result<cpal::Stream, String>
where
    F: FnMut(&mut [f32]) + Send + 'static,
{
    let err_fn = |err| eprintln!("resonate-desktop audio output error: {err}");
    let res = match fmt {
        cpal::SampleFormat::F32 => dev.build_output_stream(
            stream_cfg,
            move |out: &mut [f32], _| fill_f32(out),
            err_fn,
            None,
        ),
        cpal::SampleFormat::I16 => dev.build_output_stream(
            stream_cfg,
            move |out: &mut [i16], _| {
                let mut tmp = vec![0.0_f32; out.len()];
                fill_f32(&mut tmp);
                for (dst, &s) in out.iter_mut().zip(tmp.iter()) {
                    *dst = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                }
            },
            err_fn,
            None,
        ),
        cpal::SampleFormat::I32 => dev.build_output_stream(
            stream_cfg,
            move |out: &mut [i32], _| {
                let mut tmp = vec![0.0_f32; out.len()];
                fill_f32(&mut tmp);
                for (dst, &s) in out.iter_mut().zip(tmp.iter()) {
                    *dst = (f64::from(s.clamp(-1.0, 1.0)) * f64::from(i32::MAX)) as i32;
                }
            },
            err_fn,
            None,
        ),
        cpal::SampleFormat::U16 => dev.build_output_stream(
            stream_cfg,
            move |out: &mut [u16], _| {
                let mut tmp = vec![0.0_f32; out.len()];
                fill_f32(&mut tmp);
                for (dst, &s) in out.iter_mut().zip(tmp.iter()) {
                    *dst = ((s.clamp(-1.0, 1.0) * 0.5 + 0.5) * 65535.0) as u16;
                }
            },
            err_fn,
            None,
        ),
        other => return Err(format!("Unsupported output sample format: {other:?}")),
    };
    res.map_err(|e| format!("Failed to build output stream: {e}"))
}

fn resolve_output_device(output_id: &str) -> Option<OpenDevice> {
    if !output_id.is_empty() && output_id != "none" {
        if let Ok(found) = find_device(output_id, false) {
            return Some(found);
        }
    }
    cpal::default_host().default_output_device().map(Into::into)
}

fn run_take_playback_worker(
    file_path: &str,
    offset_secs: f64,
    output_device_id: &str,
    solo_track: Option<usize>,
    playing_flag: Arc<AtomicBool>,
    ready_tx: Sender<Result<String, String>>,
    stop_rx: Receiver<()>,
) {
    let Some(dev) = resolve_output_device(output_device_id) else {
        let _ = ready_tx.send(Err("No audio output device available".into()));
        return;
    };
    let device_label = dev.name().unwrap_or_else(|_| "Default Output".into());
    let cfg = match dev.default_output_config() {
        Ok(c) => c,
        Err(e) => {
            let _ = ready_tx.send(Err(format!("Default output config error: {e}")));
            return;
        }
    };
    let (out_ch, out_sr) = (cfg.channels() as usize, cfg.sample_rate().0.max(8_000));
    let stream_cfg: cpal::StreamConfig = cfg.clone().into();

    let mut reader = match BwfReader::open(file_path) {
        Ok(r) => r,
        Err(e) => {
            let _ = ready_tx.send(Err(format!("Failed to open WAV: {e}")));
            return;
        }
    };
    let src_sr = reader.metadata().format.sample_rate.max(8_000);
    let src_ch = reader.metadata().format.channels as usize;
    let _ = reader.seek_frame((offset_secs * f64::from(src_sr)) as u64);

    let (pcm_tx, pcm_rx) = mpsc::sync_channel::<Vec<f32>>(16);
    let feeder_stop = Arc::new(AtomicBool::new(false));
    let feeder_stop_cb = Arc::clone(&feeder_stop);
    let feeder = std::thread::spawn(move || {
        let mut raw = Vec::<f32>::new();
        while !feeder_stop_cb.load(Ordering::Relaxed) {
            raw.clear();
            let frames = match reader.read_frames_f32(READ_BLOCK_FRAMES, &mut raw) {
                Ok(n) if n > 0 => n,
                _ => break,
            };
            let mixed = mix_and_resample(
                &raw[..frames * src_ch],
                src_ch,
                src_sr,
                out_ch,
                out_sr,
                solo_track,
            );
            if pcm_tx.send(mixed).is_err() {
                break;
            }
        }
    });

    let done_flag = Arc::new(AtomicBool::new(false));
    let done_cb = Arc::clone(&done_flag);
    let mut queue = VecDeque::<f32>::new();
    let stream =
        match build_f32_adapter_stream(&dev, &stream_cfg, cfg.sample_format(), move |out| {
            fill_output_f32(out, &pcm_rx, &mut queue, &done_cb);
        }) {
            Ok(s) => s,
            Err(e) => {
                feeder_stop.store(true, Ordering::Relaxed);
                let _ = ready_tx.send(Err(e));
                return;
            }
        };
    if let Err(e) = stream.play() {
        feeder_stop.store(true, Ordering::Relaxed);
        let _ = ready_tx.send(Err(format!("Failed to start output stream: {e}")));
        return;
    }
    let _ = ready_tx.send(Ok(device_label));

    while stop_rx
        .recv_timeout(std::time::Duration::from_millis(40))
        .is_err()
    {
        if done_flag.load(Ordering::Relaxed) {
            break;
        }
    }

    feeder_stop.store(true, Ordering::Relaxed);
    drop(stream);
    let _ = feeder.join();
    playing_flag.store(false, Ordering::Relaxed);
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
            let (mut ml, mut mr) = (frame[0], frame[1]);
            if ml.abs() < 1e-6 && mr.abs() < 1e-6 && src_ch > 2 {
                let avg = frame.iter().copied().sum::<f32>() / src_ch as f32;
                ml = avg;
                mr = avg;
            }
            (ml, mr)
        };
        for c in 0..out_ch {
            let s = match c {
                0 => l,
                1 => r,
                _ => 0.5 * (l + r),
            };
            mixed.push(s.clamp(-1.0, 1.0));
        }
    }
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
mod tests {
    use super::*;

    #[test]
    fn mix_and_resample_handles_iso_solo_and_rate_conversion() {
        let mut src = Vec::new();
        for n in 0..480 {
            let s = (n as f32 / 480.0) * 0.5;
            src.extend_from_slice(&[0.0, 0.0, s, -s]);
        }
        let iso = mix_and_resample(&src, 4, 48_000, 2, 48_000, Some(2));
        assert_eq!(iso.len(), 480 * 2);
        assert!((iso[200] - iso[201]).abs() < 1e-6);
        assert!(iso[479 * 2] > 0.45);
        let resampled = mix_and_resample(&src, 4, 48_000, 2, 44_100, Some(2));
        assert_eq!(resampled.len(), 441 * 2);
    }
}
