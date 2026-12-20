//! Native hardware `cpal` output stream controller (`WASAPI` / `CoreAudio` / `ALSA` / `ASIO`).
//! Always boots OFF (`enabled = false`) for cart safety; quick-enabled via Tauri command.

use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use tauri::State;

use crate::audio_io::{active_cpal_host, AudioDeviceDto};
use crate::bus_matrix::{
    OutputBusMixer, OutputBusOptionsPatchDto, OutputMatrixStateDto, TrackMixSendPatchDto,
};
use crate::commands::SharedEngine;

pub struct LiveAudioOutput {
    pub mixer: Arc<Mutex<OutputBusMixer>>,
    live_rx: Option<crossbeam_channel::Receiver<(Vec<f32>, usize)>>,
    stream: Option<Stream>,
}

// SAFETY: `cpal::Stream` is only ever created, replaced, or dropped while holding
// the outer `DesktopEngine` mutex.
unsafe impl Send for LiveAudioOutput {}

impl LiveAudioOutput {
    pub fn new(track_count: usize) -> Self {
        Self {
            mixer: Arc::new(Mutex::new(OutputBusMixer::new(track_count))),
            live_rx: None,
            stream: None,
        }
    }

    pub fn set_live_rx(&mut self, rx: crossbeam_channel::Receiver<(Vec<f32>, usize)>) {
        self.live_rx = Some(rx);
    }

    pub fn snapshot(&self) -> OutputMatrixStateDto {
        self.mixer
            .lock()
            .map(|g| g.state.clone())
            .unwrap_or_else(|_| OutputBusMixer::new(16).state)
    }

    pub fn list_output_devices(&self) -> Vec<AudioDeviceDto> {
        let host = active_cpal_host();
        let backend = format!("{:?}", host.id());
        let default_name = host
            .default_output_device()
            .and_then(|d| d.name().ok())
            .unwrap_or_default();

        let mut devices = Vec::new();
        if let Ok(iter) = host.output_devices() {
            for (idx, dev) in iter.enumerate() {
                let name = dev.name().unwrap_or_else(|_| format!("Output {idx}"));
                let cfg = dev.default_output_config().ok();
                let channels = cfg.as_ref().map(|c| c.channels()).unwrap_or(2);
                let sample_rate = cfg.as_ref().map(|c| c.sample_rate().0).unwrap_or(48_000);
                devices.push(AudioDeviceDto {
                    id: format!("out:{name}"),
                    is_default: !default_name.is_empty() && name == default_name,
                    name,
                    channels,
                    sample_rate,
                    backend: backend.clone(),
                });
            }
        }
        devices
    }

    /// Enable or disable the hardware output stream. Safe-boot starts OFF.
    pub fn set_enabled(&mut self, enabled: bool, device_id: Option<String>) -> OutputMatrixStateDto {
        self.stream = None;

        if !enabled {
            if let Ok(mut g) = self.mixer.lock() {
                g.state.enabled = false;
                g.state.live_stream_active = false;
                g.state.selected_device_name = "OFF (Safe Boot)".into();
                g.state.status_message =
                    "Hardware outputs OFF (safe boot — click HW OUT to enable)".into();
                return g.state.clone();
            }
            return self.snapshot();
        }

        let host = active_cpal_host();
        let target_name = device_id
            .as_deref()
            .and_then(|id| id.strip_prefix("out:"))
            .map(|s| s.to_owned());

        let chosen_dev = if let Some(ref wanted) = target_name {
            host.output_devices()
                .ok()
                .and_then(|mut it| it.find(|d| d.name().ok().as_deref() == Some(wanted.as_str())))
                .or_else(|| host.default_output_device())
        } else {
            host.default_output_device()
        };

        let Some(device) = chosen_dev else {
            if let Ok(mut g) = self.mixer.lock() {
                g.state.enabled = true;
                g.state.live_stream_active = false;
                g.state.selected_device_id = device_id;
                g.state.selected_device_name = "Virtual Bus Monitor (No Host Audio Out)".into();
                g.state.status_message =
                    "HW OUT armed in virtual mode (no physical output device detected)".into();
                return g.state.clone();
            }
            return self.snapshot();
        };

        let dev_name = device.name().unwrap_or_else(|_| "Default Output".into());
        let Ok(default_cfg) = device.default_output_config() else {
            if let Ok(mut g) = self.mixer.lock() {
                g.state.enabled = true;
                g.state.live_stream_active = false;
                g.state.selected_device_name = format!("{dev_name} (config unavailable)");
                g.state.status_message = "Could not query output device config".into();
                return g.state.clone();
            }
            return self.snapshot();
        };

        let channels = default_cfg.channels() as usize;
        let sample_rate = default_cfg.sample_rate().0;
        let sample_format = default_cfg.sample_format();
        let stream_cfg: cpal::StreamConfig = default_cfg.into();

        if let Ok(mut g) = self.mixer.lock() {
            g.configure_sample_rate(sample_rate);
            g.state.enabled = true;
            g.state.selected_device_id = Some(format!("out:{dev_name}"));
            g.state.selected_device_name = dev_name.clone();
            g.state.output_channels = channels.max(2) as u16;
        }

        let mixer_ref = Arc::clone(&self.mixer);
        let rx_opt = self.live_rx.clone();
        let err_fn = |err| eprintln!("resonate-desktop audio output stream error: {err}");
        let render_f32 = move |dst: &mut [f32]| {
            if let Ok(mut g) = mixer_ref.try_lock() {
                if let Some(ref rx) = rx_opt {
                    for (chunk, in_ch) in rx.try_iter() {
                        g.push_live_input(&chunk, in_ch);
                    }
                }
                g.render_live_block(dst, channels, sample_rate);
            } else {
                dst.fill(0.0);
            }
        };

        let built = match sample_format {
            SampleFormat::F32 => device.build_output_stream(&stream_cfg, move |data: &mut [f32], _| render_f32(data), err_fn, None),
            SampleFormat::I16 => device.build_output_stream(&stream_cfg, move |data: &mut [i16], _| {
                let mut tmp = vec![0.0f32; data.len()]; render_f32(&mut tmp);
                for (d, &s) in data.iter_mut().zip(tmp.iter()) { *d = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16; }
            }, err_fn, None),
            SampleFormat::U16 => device.build_output_stream(&stream_cfg, move |data: &mut [u16], _| {
                let mut tmp = vec![0.0f32; data.len()]; render_f32(&mut tmp);
                for (d, &s) in data.iter_mut().zip(tmp.iter()) { *d = (((s.clamp(-1.0, 1.0) + 1.0) * 0.5) * u16::MAX as f32) as u16; }
            }, err_fn, None),
            SampleFormat::I32 => device.build_output_stream(&stream_cfg, move |data: &mut [i32], _| {
                let mut tmp = vec![0.0f32; data.len()]; render_f32(&mut tmp);
                for (d, &s) in data.iter_mut().zip(tmp.iter()) { *d = (s.clamp(-1.0, 1.0) as f64 * i32::MAX as f64) as i32; }
            }, err_fn, None),
            SampleFormat::U32 => device.build_output_stream(&stream_cfg, move |data: &mut [u32], _| {
                let mut tmp = vec![0.0f32; data.len()]; render_f32(&mut tmp);
                for (d, &s) in data.iter_mut().zip(tmp.iter()) { *d = (((s.clamp(-1.0, 1.0) as f64 + 1.0) * 0.5) * u32::MAX as f64) as u32; }
            }, err_fn, None),
            SampleFormat::F64 => device.build_output_stream(&stream_cfg, move |data: &mut [f64], _| {
                let mut tmp = vec![0.0f32; data.len()]; render_f32(&mut tmp);
                for (d, &s) in data.iter_mut().zip(tmp.iter()) { *d = s as f64; }
            }, err_fn, None),
            _ => {
                if let Ok(mut g) = self.mixer.lock() {
                    g.state.live_stream_active = false;
                    g.state.status_message = format!("Unsupported output sample format: {sample_format:?}");
                    return g.state.clone();
                }
                return self.snapshot();
            }
        };

        match built {
            Ok(stream) => {
                if stream.play().is_ok() {
                    self.stream = Some(stream);
                    if let Ok(mut g) = self.mixer.lock() {
                        g.state.live_stream_active = true;
                        g.state.status_message =
                            format!("LIVE HW OUT: {dev_name} ({channels}ch @ {sample_rate} Hz)");
                        return g.state.clone();
                    }
                }
            }
            Err(e) => {
                if let Ok(mut g) = self.mixer.lock() {
                    g.state.live_stream_active = false;
                    g.state.status_message = format!("HW OUT stream fallback ({e})");
                    return g.state.clone();
                }
            }
        }
        self.snapshot()
    }
}

#[tauri::command]
pub async fn list_output_devices(engine: State<'_, SharedEngine>) -> Result<Vec<AudioDeviceDto>, String> {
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
    let eng = engine.0.lock().map_err(|_| "engine lock poisoned".to_owned())?;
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
    let eng = engine.0.lock().map_err(|_| "engine lock poisoned".to_owned())?;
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
    let eng = engine.0.lock().map_err(|_| "engine lock poisoned".to_owned())?;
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
    let eng = engine.0.lock().map_err(|_| "engine lock poisoned".to_owned())?;
    if let Ok(mut g) = eng.audio_out.mixer.lock() {
        g.apply_track_send(&patch);
    }
    Ok(eng.audio_out.snapshot())
}
