//! Native hardware `cpal` output stream controller (`WASAPI` / `CoreAudio` / `ALSA` / `ASIO`).
//! Always boots OFF (`enabled = false`) for cart safety; quick-enabled via Tauri command.
//!
//! The `cpal::Stream` lives on its own thread (like the input stream), so no `unsafe Send`
//! is needed. A requested device that is missing is an error — audio is never silently
//! re-routed to the system default output (e.g. laptop speakers on set).

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::SampleFormat;
use tauri::State;

use crate::audio_io::{active_cpal_host, enumerate_devices, find_device, AudioDeviceDto};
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

/// Render state owned by the output callback (pre-allocated scratch, no per-callback alloc).
struct RtRender {
    mixer: Arc<Mutex<OutputBusMixer>>,
    rx: Option<LiveBusRx>,
    scratch: Vec<f32>,
    channels: usize,
    sample_rate: u32,
}

impl RtRender {
    fn render_f32(&mut self, dst: &mut [f32], latency: Duration) {
        if let Ok(mut g) = self.mixer.try_lock() {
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
    dev.build_output_stream(
        cfg,
        move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
            let ts = info.timestamp();
            let latency = ts.playback.duration_since(&ts.callback).unwrap_or_default();
            rt.render_into(data, latency, conv);
        },
        |err| eprintln!("resonate-desktop audio output stream error: {err}"),
        None,
    )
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
        enumerate_devices(&active_cpal_host(), false, "out:")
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
            let host = active_cpal_host();
            let device = match wanted.as_deref() {
                Some(id) => match find_device(&host, id, false) {
                    Some(d) => d,
                    None => {
                        let _ = ready_tx.send(Err(format!(
                            "Output device '{id}' not found — HW OUT left OFF (no fallback to system default)"
                        )));
                        return;
                    }
                },
                None => match host.default_output_device() {
                    Some(d) => d,
                    None => {
                        let _ = ready_tx.send(Err("No output device available".into()));
                        return;
                    }
                },
            };
            let name = wanted
                .clone()
                .unwrap_or_else(|| device.name().unwrap_or_else(|_| "Output".into()));
            let cfg = match device.default_output_config() {
                Ok(c) => c,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("Could not query output config: {e}")));
                    return;
                }
            };
            let channels = cfg.channels() as usize;
            let sample_rate = cfg.sample_rate().0;
            if let Ok(mut g) = mixer.lock() {
                g.configure_sample_rate(sample_rate);
            }
            let stream_cfg: cpal::StreamConfig = cfg.clone().into();
            let rt = RtRender {
                mixer: Arc::clone(&mixer),
                rx,
                scratch: vec![0.0; channels.max(1) * 16_384],
                channels,
                sample_rate,
            };
            let built = match cfg.sample_format() {
                SampleFormat::F32 => build_output(&device, &stream_cfg, rt, |s| s),
                SampleFormat::I16 => build_output(&device, &stream_cfg, rt, out_i16),
                SampleFormat::U16 => build_output(&device, &stream_cfg, rt, out_u16),
                SampleFormat::I32 => build_output(&device, &stream_cfg, rt, out_i32),
                SampleFormat::U32 => build_output(&device, &stream_cfg, rt, out_u32),
                SampleFormat::F64 => build_output(&device, &stream_cfg, rt, out_f64),
                other => {
                    let _ =
                        ready_tx.send(Err(format!("Unsupported output sample format: {other:?}")));
                    return;
                }
            };
            let stream = match built {
                Ok(s) => s,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("Failed to open output stream: {e}")));
                    return;
                }
            };
            if let Err(e) = stream.play() {
                let _ = ready_tx.send(Err(format!("Failed to start output stream: {e}")));
                return;
            }
            if ready_tx.send(Ok((name, channels, sample_rate))).is_err() {
                return;
            }
            let _ = stop_rx.recv();
            drop(stream);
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
                    g.state.status_message =
                        format!("LIVE HW OUT: {name} ({channels}ch @ {sample_rate} Hz)");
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
        Ok(g.audio_out.set_enabled(enabled, device_id))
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
    let eng = engine
        .0
        .lock()
        .map_err(|_| "engine lock poisoned".to_owned())?;
    if let Ok(mut g) = eng.audio_out.mixer.lock() {
        g.apply_track_send(&patch);
    }
    Ok(eng.audio_out.snapshot())
}
