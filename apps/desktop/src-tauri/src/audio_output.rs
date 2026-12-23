//! Native hardware `cpal` output stream controller (`WASAPI` / `CoreAudio` / `ALSA` / `ASIO`).
//! Always boots OFF (`enabled = false`) for cart safety; quick-enabled via Tauri command.
//!
//! The `cpal::Stream` lives on its own thread (like the input stream), so no `unsafe Send`
//! is needed. A requested device that is missing is an error — audio is never silently
//! re-routed to the system default output (e.g. laptop speakers on set).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::SampleFormat;
use tauri::State;

use crate::audio_io::keep_alive::{Look, StallWatch, WATCH_EVERY};
use crate::audio_io::{enumerate_devices, find_device, pick_config, AudioDeviceDto, OpenDevice};
use crate::bus_matrix::{
    OutputBusMixer, OutputBusOptionsPatchDto, OutputMatrixStateDto, TrackMixSendPatchDto,
};
use crate::commands::SharedEngine;

/// Live input blocks for the bus mixer: `(interleaved samples, channels, sample rate)`.
pub type LiveBusRx = crossbeam_channel::Receiver<(Vec<f32>, usize, u32)>;

pub struct LiveAudioOutput {
    pub mixer: Arc<Mutex<OutputBusMixer>>,
    live_rx: Option<LiveBusRx>,
    stop_tx: Option<Sender<()>>,
}

/// Sign of life of an output stream.
#[derive(Default)]
struct Pulse {
    /// Blocks played so far.
    played: AtomicU64,
    failed: AtomicBool,
}

/// Render state owned by the output callback (pre-allocated scratch, no per-callback alloc).
struct RtRender {
    mixer: Arc<Mutex<OutputBusMixer>>,
    rx: Option<LiveBusRx>,
    scratch: Vec<f32>,
    channels: usize,
    sample_rate: u32,
    /// So a stopped output is noticed.
    pulse: Arc<Pulse>,
    /// Size of the sound card's buffer: the largest block it ever asked for.
    buffer_frames: usize,
}

/// Time until the first sample of a block of `frames` is heard. On Linux the audio library
/// reports no delay at all, but there every block fills the card's buffer to the top, so
/// whatever the block leaves over is still waiting to be played before it.
fn output_latency(reported: Duration, frames: usize, buffer: usize, sample_rate: u32) -> Duration {
    if !cfg!(target_os = "linux") {
        return reported;
    }
    let waiting = buffer.saturating_sub(frames) as f64 / f64::from(sample_rate.max(1));
    reported.max(Duration::from_secs_f64(waiting))
}

/// Meters, settings and the timecode clock each hold the mixer for a few microseconds. Wait
/// for them: a silent block instead would tear a hole in LTC OUT and click in the headphones.
fn wait_for_mixer(
    mixer: &Mutex<OutputBusMixer>,
    patience: Duration,
) -> Option<std::sync::MutexGuard<'_, OutputBusMixer>> {
    let started = Instant::now();
    for tries in 0_u32.. {
        match mixer.try_lock() {
            Ok(g) => return Some(g),
            Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(TryLockError::WouldBlock) if started.elapsed() > patience => break,
            // Whoever holds it may need this processor to finish.
            Err(TryLockError::WouldBlock) if tries > 100 => {
                std::thread::sleep(Duration::from_micros(100));
            }
            Err(TryLockError::WouldBlock) => std::thread::yield_now(),
        }
    }
    None
}

impl RtRender {
    fn render_f32(&mut self, dst: &mut [f32], latency: Duration) {
        let block = dst.len() as f64 / (self.channels * self.sample_rate.max(1) as usize) as f64;
        if let Some(mut g) = wait_for_mixer(&self.mixer, Duration::from_secs_f64(block / 2.0)) {
            if let Some(ref rx) = self.rx {
                for (chunk, in_ch, in_sr) in rx.try_iter() {
                    g.push_live_input_at(&chunk, in_ch, in_sr);
                }
            }
            g.begin_ltc_block(Instant::now(), latency);
            g.render_live_block(dst, self.channels, self.sample_rate);
        } else {
            dst.fill(0.0);
        }
    }

    fn render_into<T: Copy>(&mut self, data: &mut [T], latency: Duration, conv: fn(f32) -> T) {
        self.pulse.played.fetch_add(1, Ordering::Relaxed);
        if self.scratch.len() < data.len() {
            self.scratch.resize(data.len(), 0.0);
        }
        let mut tmp = std::mem::take(&mut self.scratch);
        self.render_f32(&mut tmp[..data.len()], latency);
        for (d, &s) in data.iter_mut().zip(tmp.iter()) {
            *d = conv(s);
        }
        self.scratch = tmp;
    }
}

fn out_i16(s: f32) -> i16 {
    (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
}
fn out_u16(s: f32) -> u16 {
    (((s.clamp(-1.0, 1.0) + 1.0) * 0.5) * f32::from(u16::MAX)) as u16
}
fn out_i32(s: f32) -> i32 {
    (f64::from(s.clamp(-1.0, 1.0)) * f64::from(i32::MAX)) as i32
}
fn out_u32(s: f32) -> u32 {
    (((f64::from(s.clamp(-1.0, 1.0)) + 1.0) * 0.5) * f64::from(u32::MAX)) as u32
}
fn out_f64(s: f32) -> f64 {
    f64::from(s)
}

fn build_output<T>(
    dev: &cpal::Device,
    cfg: &cpal::StreamConfig,
    mut rt: RtRender,
    conv: fn(f32) -> T,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: cpal::SizedSample + Copy + Send + 'static,
{
    let pulse = Arc::clone(&rt.pulse);
    dev.build_output_stream(
        cfg,
        move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
            let ts = info.timestamp();
            let reported = ts.playback.duration_since(&ts.callback).unwrap_or_default();
            let frames = data.len() / rt.channels.max(1);
            rt.buffer_frames = rt.buffer_frames.max(frames);
            let latency = output_latency(reported, frames, rt.buffer_frames, rt.sample_rate);
            rt.render_into(data, latency, conv);
        },
        move |err| {
            // A broken stream repeats its error thousands of times a second.
            if !pulse.failed.swap(true, Ordering::Relaxed) {
                eprintln!("resonate-desktop audio output stream error: {err}");
            }
        },
        None,
    )
}

fn live_message(name: &str, channels: usize, sample_rate: u32) -> String {
    format!("LIVE HW OUT: {name} ({channels}ch @ {sample_rate} Hz)")
}

struct Opened {
    /// Declared before `dev`, so the stream closes before its device.
    _stream: cpal::Stream,
    dev: OpenDevice,
    name: String,
    channels: usize,
    sample_rate: u32,
}

/// Open and start the output `wanted`, or the system default. `known` saves looking for it.
fn open_output(
    wanted: Option<&str>,
    known: Option<OpenDevice>,
    session_rate: u32,
    mixer: &Arc<Mutex<OutputBusMixer>>,
    rx: &Option<LiveBusRx>,
    pulse: &Arc<Pulse>,
) -> Result<Opened, String> {
    let dev = match (known, wanted) {
        (Some(d), _) => d,
        (None, Some(id)) => find_device(id, false)
            .map_err(|e| format!("{e} — HW OUT left OFF (no fallback to system default)"))?,
        (None, None) => cpal::default_host()
            .default_output_device()
            .ok_or("No output device available")?
            .into(),
    };
    let name = match wanted {
        Some(id) => id.to_owned(),
        None => dev.name().unwrap_or_else(|_| "Output".into()),
    };
    // At the rate of the inputs: an interface usually has one clock for both directions.
    let (cfg, _) = pick_config(&dev, false, session_rate)?;
    let channels = cfg.channels() as usize;
    let sample_rate = cfg.sample_rate().0;
    if let Ok(mut g) = mixer.lock() {
        g.configure_sample_rate(sample_rate);
    }
    let sc: cpal::StreamConfig = cfg.clone().into();
    let rt = RtRender {
        mixer: Arc::clone(mixer),
        rx: rx.clone(),
        scratch: vec![0.0; channels.max(1) * 16_384],
        channels,
        sample_rate,
        pulse: Arc::clone(pulse),
        buffer_frames: 0,
    };
    let stream = match cfg.sample_format() {
        SampleFormat::F32 => build_output(&dev, &sc, rt, |s| s),
        SampleFormat::I16 => build_output(&dev, &sc, rt, out_i16),
        SampleFormat::U16 => build_output(&dev, &sc, rt, out_u16),
        SampleFormat::I32 => build_output(&dev, &sc, rt, out_i32),
        SampleFormat::U32 => build_output(&dev, &sc, rt, out_u32),
        SampleFormat::F64 => build_output(&dev, &sc, rt, out_f64),
        other => return Err(format!("Unsupported output sample format: {other:?}")),
    }
    .map_err(|e| format!("Failed to open output stream: {e}"))?;
    stream
        .play()
        .map_err(|e| format!("Failed to start output stream: {e}"))?;
    Ok(Opened {
        _stream: stream,
        dev,
        name,
        channels,
        sample_rate,
    })
}

impl LiveAudioOutput {
    pub fn new(track_count: usize) -> Self {
        Self {
            mixer: Arc::new(Mutex::new(OutputBusMixer::new(track_count))),
            live_rx: None,
            stop_tx: None,
        }
    }

    pub fn set_live_rx(&mut self, rx: LiveBusRx) {
        self.live_rx = Some(rx);
    }

    pub fn snapshot(&self) -> OutputMatrixStateDto {
        self.mixer
            .lock()
            .map(|g| g.state.clone())
            .unwrap_or_else(|_| OutputBusMixer::new(16).state)
    }

    pub fn list_output_devices(&self) -> Vec<AudioDeviceDto> {
        enumerate_devices(false, "out:")
    }

    fn with_state(&self, f: impl FnOnce(&mut OutputBusMixer)) -> OutputMatrixStateDto {
        if let Ok(mut g) = self.mixer.lock() {
            f(&mut g);
            return g.state.clone();
        }
        self.snapshot()
    }

    fn stop_stream(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
    }

    /// Enable or disable the hardware output stream. Safe-boot starts OFF.
    pub fn set_enabled(
        &mut self,
        enabled: bool,
        device_id: Option<String>,
        session_rate: u32,
    ) -> OutputMatrixStateDto {
        self.stop_stream();

        if !enabled {
            return self.with_state(|g| {
                g.state.enabled = false;
                g.state.live_stream_active = false;
                g.state.selected_device_name = "OFF (Safe Boot)".into();
                g.state.status_message =
                    "Hardware outputs OFF (safe boot — click HW OUT to enable)".into();
            });
        }

        let wanted = device_id
            .as_deref()
            .map(|id| id.strip_prefix("out:").unwrap_or(id).to_owned());
        let mixer = Arc::clone(&self.mixer);
        let rx = self.live_rx.clone();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(String, usize, u32), String>>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();

        std::thread::spawn(move || {
            let pulse = Arc::new(Pulse::default());
            let first =
                match open_output(wanted.as_deref(), None, session_rate, &mixer, &rx, &pulse) {
                    Ok(o) => o,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
            let name = first.name.clone();
            if ready_tx
                .send(Ok((name.clone(), first.channels, first.sample_rate)))
                .is_err()
            {
                return;
            }
            // Keep it running: open it again when the sound card stops taking audio.
            let mut open = Some(first);
            let mut watch = StallWatch::default();
            while stop_rx.recv_timeout(WATCH_EVERY) == Err(RecvTimeoutError::Timeout) {
                let look = watch.look(
                    pulse.played.load(Ordering::Relaxed),
                    pulse.failed.load(Ordering::Relaxed),
                );
                if !matches!(look, Look::Stopped | Look::StillStopped) {
                    continue;
                }
                // Restarting the same device is quickest. If that did not help, find it afresh.
                let dev = open.take().map(|o| o.dev);
                pulse.failed.store(false, Ordering::Relaxed);
                let again = dev.filter(|_| look == Look::Stopped);
                let msg = match open_output(Some(&name), again, session_rate, &mixer, &rx, &pulse) {
                    Ok(o) => {
                        let msg = live_message(&name, o.channels, o.sample_rate);
                        open = Some(o);
                        msg
                    }
                    Err(e) => format!("HW OUT stopped, trying again: {e}"),
                };
                if stop_rx.try_recv() != Err(TryRecvError::Empty) {
                    break; // switched off meanwhile: leave its status alone
                }
                eprintln!("resonate-desktop audio output stopped: {msg}");
                if let Ok(mut g) = mixer.lock() {
                    g.state.live_stream_active = open.is_some();
                    g.state.status_message = msg;
                }
            }
        });

        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok((name, channels, sample_rate))) => {
                self.stop_tx = Some(stop_tx);
                self.with_state(|g| {
                    g.state.enabled = true;
                    g.state.live_stream_active = true;
                    g.state.selected_device_id = Some(format!("out:{name}"));
                    g.state.selected_device_name = name.clone();
                    g.state.output_channels = channels.max(2) as u16;
                    g.state.status_message = live_message(&name, channels, sample_rate);
                })
            }
            Ok(Err(msg)) => self.with_state(|g| {
                g.state.enabled = false;
                g.state.live_stream_active = false;
                g.state.status_message = msg;
            }),
            Err(_) => self.with_state(|g| {
                g.state.enabled = false;
                g.state.live_stream_active = false;
                g.state.status_message = "Timed out opening output stream".into();
            }),
        }
    }
}

#[tauri::command]
pub async fn list_output_devices(
    engine: State<'_, SharedEngine>,
) -> Result<Vec<AudioDeviceDto>, String> {
    let eng = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || {
        let g = eng.lock().map_err(|_| "engine lock poisoned".to_owned())?;
        Ok(g.audio_out.list_output_devices())
    })
    .await
    .map_err(|e| format!("list_output_devices join error: {e}"))?
}

#[tauri::command]
pub fn get_output_matrix_state(
    engine: State<'_, SharedEngine>,
) -> Result<OutputMatrixStateDto, String> {
    let eng = engine
        .0
        .lock()
        .map_err(|_| "engine lock poisoned".to_owned())?;
    Ok(eng.audio_out.snapshot())
}

#[tauri::command]
pub async fn set_hardware_output_enabled(
    engine: State<'_, SharedEngine>,
    enabled: bool,
    device_id: Option<String>,
) -> Result<OutputMatrixStateDto, String> {
    let eng = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || {
        let mut g = eng.lock().map_err(|_| "engine lock poisoned".to_owned())?;
        let rate = if g.audio.live_active {
            g.audio.active_sample_rate
        } else {
            g.state.sample_rate
        };
        Ok(g.audio_out.set_enabled(enabled, device_id, rate))
    })
    .await
    .map_err(|e| format!("set_hardware_output_enabled join error: {e}"))?
}

#[tauri::command]
pub fn set_bus_output_route(
    engine: State<'_, SharedEngine>,
    bus_index: usize,
    physical_channel: u16,
) -> Result<OutputMatrixStateDto, String> {
    let eng = engine
        .0
        .lock()
        .map_err(|_| "engine lock poisoned".to_owned())?;
    if let Ok(mut g) = eng.audio_out.mixer.lock() {
        g.set_bus_route(bus_index, physical_channel);
    }
    Ok(eng.audio_out.snapshot())
}

#[tauri::command]
pub fn set_output_bus_options(
    engine: State<'_, SharedEngine>,
    patch: OutputBusOptionsPatchDto,
) -> Result<OutputMatrixStateDto, String> {
    let eng = engine
        .0
        .lock()
        .map_err(|_| "engine lock poisoned".to_owned())?;
    if let Ok(mut g) = eng.audio_out.mixer.lock() {
        g.apply_options(&patch);
    }
    Ok(eng.audio_out.snapshot())
}

#[tauri::command]
pub fn set_track_mix_send(
    engine: State<'_, SharedEngine>,
    patch: TrackMixSendPatchDto,
) -> Result<OutputMatrixStateDto, String> {
    let mut eng = engine
        .0
        .lock()
        .map_err(|_| "engine lock poisoned".to_owned())?;
    if let Ok(mut g) = eng.audio_out.mixer.lock() {
        g.apply_track_send(&patch);
    }
    if let (Some(on), Some(t)) = (patch.mute, eng.state.tracks.get_mut(patch.index)) {
        t.mute = on; // what the track list shows, also after a reload
    }
    Ok(eng.audio_out.snapshot())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_mixer_never_silences_a_block() {
        let mixer = Arc::new(Mutex::new(OutputBusMixer::new(16)));
        if let Ok(mut g) = mixer.lock() {
            // Outputs on, with a slate tone, so every block must carry sound.
            g.state.enabled = true;
            g.state.slate_active = true;
        }
        let mut rt = RtRender {
            mixer: Arc::clone(&mixer),
            rx: None,
            scratch: Vec::new(),
            channels: 8,
            sample_rate: 48_000,
            pulse: Arc::default(),
            buffer_frames: 0,
        };
        let mut silent = 0;
        for _ in 0..20 {
            // The block comes due while someone holds the mixer, who lets go 3 ms later.
            let (held_tx, held) = mpsc::channel();
            let holder = {
                let mixer = Arc::clone(&mixer);
                std::thread::spawn(move || {
                    let guard = mixer.lock();
                    let _ = held_tx.send(());
                    std::thread::sleep(Duration::from_millis(3));
                    drop(guard);
                })
            };
            held.recv().expect("mixer held");
            let mut block = vec![0.0_f32; 8 * 9_600];
            rt.render_f32(&mut block, Duration::ZERO);
            silent += usize::from(block.iter().all(|s| *s == 0.0));
            holder.join().expect("holder");
        }
        assert_eq!(silent, 0, "of 20 blocks");
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn delay_is_worked_out_from_the_buffer_when_the_library_reports_none() {
        let ms = |reported, frames| {
            let d = output_latency(Duration::from_millis(reported), frames, 4_800, 48_000);
            (d.as_secs_f64() * 1000.0).round()
        };
        assert_eq!(ms(0, 4_800), 0.0, "the first block starts an empty buffer");
        assert_eq!(ms(0, 1_200), 75.0);
        assert_eq!(
            ms(0, 1_680),
            65.0,
            "a late, larger block has less waiting before it"
        );
        assert_eq!(
            ms(80, 1_200),
            80.0,
            "a longer reported delay includes the converter"
        );
    }
}
