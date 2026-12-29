//! Reading a take and feeding it to the output.

use super::{open_player, resolve_output_device};
use rr_bwf::{BwfReader, TrackFunction};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

pub(super) const READ_BLOCK_FRAMES: usize = 2048;

/// Put one stereo frame on OUT 1/2 (the headphones). The other outputs of an interface carry
/// mix, IFB and LTC, so they stay silent.
pub(super) fn to_phones(frame: &mut [f32], l: f32, r: f32) {
    frame.fill(0.0);
    match frame {
        [one] => *one = 0.5 * (l + r),
        [left, right, ..] => (*left, *right) = (l, r),
        [] => {}
    }
}

/// For a take without a mix: every track at the same level, in the middle. Returns the length.
pub(super) fn fold_to_mono(raw: &mut [f32], channels: usize) -> usize {
    let frames = raw.len() / channels.max(1);
    for i in 0..frames {
        let all: f32 = raw[i * channels..(i + 1) * channels].iter().sum();
        raw[i] = all / channels as f32;
    }
    frames
}

pub(super) fn run_take_playback_worker(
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

pub(super) fn fill_output_f32(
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
pub(super) fn mix_and_resample(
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
pub(super) fn resample(mixed: Vec<f32>, out_ch: usize, src_sr: u32, out_sr: u32) -> Vec<f32> {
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

/// Until the sound is stopped, whoever could stop it is gone, or it is over or fails.
pub(super) fn play_until_stopped(stop: &Receiver<()>, done: &AtomicBool) {
    while stop.recv_timeout(Duration::from_millis(40)) == Err(RecvTimeoutError::Timeout) {
        if done.load(Ordering::Relaxed) {
            break;
        }
    }
}
