//! Live OS audio interface enumeration & lock-free capture via `cpal` (Windows WASAPI / Linux).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::{Deserialize, Serialize};

pub const VIRTUAL_DEVICE_ID: &str = "virtual";
pub const NONE_DEVICE_ID: &str = "none";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceDto {
    pub id: String,
    pub name: String,
    pub channels: u16,
    pub sample_rate: u32,
    pub is_default: bool,
    pub backend: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceListDto {
    pub inputs: Vec<AudioDeviceDto>,
    pub outputs: Vec<AudioDeviceDto>,
    pub active_input: String,
    pub active_output: String,
    pub live_active: bool,
    pub status_message: String,
}

/// Lock-free per-channel live peak accumulator written by the `cpal` audio callback
/// and read+cleared at 60fps by the UI meter emitter.
pub struct LiveMeterTap {
    peaks: Vec<AtomicU32>,
}

impl LiveMeterTap {
    pub fn new(max_channels: usize) -> Self {
        let mut peaks = Vec::with_capacity(max_channels);
        for _ in 0..max_channels {
            peaks.push(AtomicU32::new(0.0_f32.to_bits()));
        }
        Self { peaks }
    }

    /// Called on the real-time `cpal` callback thread — zero allocations, zero locks.
    pub fn push_interleaved_f32(&self, data: &[f32], channels: usize) {
        if channels == 0 {
            return;
        }
        let limit = channels.min(self.peaks.len());
        for frame in data.chunks_exact(channels) {
            for (ch, &sample) in frame.iter().take(limit).enumerate() {
                let mag = sample.abs();
                let slot = &self.peaks[ch];
                let mut cur = slot.load(Ordering::Relaxed);
                while mag > f32::from_bits(cur) {
                    match slot.compare_exchange_weak(
                        cur,
                        mag.to_bits(),
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    ) {
                        Ok(_) => break,
                        Err(actual) => cur = actual,
                    }
                }
            }
        }
    }

    /// Read and reset the peak magnitude for channel `ch` (called at 60fps).
    pub fn take_channel_peak(&self, ch: usize) -> f32 {
        self.peaks
            .get(ch)
            .map(|slot| f32::from_bits(slot.swap(0.0_f32.to_bits(), Ordering::Relaxed)))
            .unwrap_or(0.0)
    }
}

/// Holds an active `cpal` input stream on a dedicated worker thread so `DesktopEngine` stays `Send`.
pub struct LiveAudioSession {
    pub active_input_id: String,
    pub active_output_id: String,
    pub active_channels: usize,
    pub active_sample_rate: u32,
    pub live_active: bool,
    pub status_message: String,
    pub tap: Arc<LiveMeterTap>,
    stop_tx: Option<std::sync::mpsc::Sender<()>>,
}

impl LiveAudioSession {
    pub fn new(max_channels: usize) -> Self {
        Self {
            active_input_id: NONE_DEVICE_ID.to_owned(),
            active_output_id: NONE_DEVICE_ID.to_owned(),
            active_channels: 0,
            active_sample_rate: 48_000,
            live_active: false,
            status_message: "No audio interface selected — open Settings -> Audio Engine".into(),
            tap: Arc::new(LiveMeterTap::new(max_channels)),
            stop_tx: None,
        }
    }

    pub fn stop_stream(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        self.live_active = false;
        self.active_channels = 0;
    }

    /// Select an input & output device. `"virtual"` enables Virtual Test Signal mode;
    /// `"none"` stays silent/idle; any real OS device name opens a live `cpal` capture stream.
    pub fn select_devices(
        &mut self,
        input_id: &str,
        output_id: &str,
    ) -> Result<AudioDeviceListDto, String> {
        self.stop_stream();
        self.active_output_id = output_id.to_owned();

        if input_id == NONE_DEVICE_ID || input_id.is_empty() {
            self.active_input_id = NONE_DEVICE_ID.to_owned();
            self.status_message = "Idle — select an audio input interface".into();
            return Ok(self.list_devices());
        }

        if input_id == VIRTUAL_DEVICE_ID {
            self.active_input_id = VIRTUAL_DEVICE_ID.to_owned();
            self.live_active = false;
            self.status_message = "Virtual Test Signal Simulator (Demo Mode)".into();
            return Ok(self.list_devices());
        }

        let target_name = input_id.to_owned();
        let tap = Arc::clone(&self.tap);
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(usize, u32), String>>();
        let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();

        std::thread::spawn(move || {
            let host = cpal::default_host();
            let device = host
                .input_devices()
                .ok()
                .and_then(|mut it| it.find(|d| d.name().ok().as_deref() == Some(&target_name)));
            let Some(dev) = device else {
                let _ = ready_tx.send(Err(format!("Input device not found: {target_name}")));
                return;
            };
            let cfg = match dev.default_input_config() {
                Ok(c) => c,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("Default input config error: {e}")));
                    return;
                }
            };
            let ch = cfg.channels() as usize;
            let sr = cfg.sample_rate().0;
            let stream_cfg: cpal::StreamConfig = cfg.clone().into();
            let err_fn = |err| eprintln!("resonate-desktop audio input error: {err}");
            let stream_res = match cfg.sample_format() {
                cpal::SampleFormat::F32 => dev.build_input_stream(
                    &stream_cfg,
                    move |data: &[f32], _| tap.push_interleaved_f32(data, ch),
                    err_fn,
                    None,
                ),
                cpal::SampleFormat::I16 => dev.build_input_stream(
                    &stream_cfg,
                    move |data: &[i16], _| {
                        let mut tmp = [0.0_f32; 256];
                        for chunk in data.chunks(256) {
                            for (dst, &src) in tmp.iter_mut().zip(chunk.iter()) {
                                *dst = src as f32 / 32768.0;
                            }
                            tap.push_interleaved_f32(&tmp[..chunk.len()], ch);
                        }
                    },
                    err_fn,
                    None,
                ),
                cpal::SampleFormat::U16 => dev.build_input_stream(
                    &stream_cfg,
                    move |data: &[u16], _| {
                        let mut tmp = [0.0_f32; 256];
                        for chunk in data.chunks(256) {
                            for (dst, &src) in tmp.iter_mut().zip(chunk.iter()) {
                                *dst = (src as f32 - 32768.0) / 32768.0;
                            }
                            tap.push_interleaved_f32(&tmp[..chunk.len()], ch);
                        }
                    },
                    err_fn,
                    None,
                ),
                other => {
                    let _ = ready_tx.send(Err(format!("Unsupported sample format: {other:?}")));
                    return;
                }
            };

            let stream = match stream_res {
                Ok(s) => s,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("Failed to open audio stream: {e}")));
                    return;
                }
            };
            if let Err(e) = stream.play() {
                let _ = ready_tx.send(Err(format!("Failed to start audio stream: {e}")));
                return;
            }
            let _ = ready_tx.send(Ok((ch, sr)));
            let _ = stop_rx.recv();
            drop(stream);
        });

        match ready_rx.recv_timeout(std::time::Duration::from_secs(3)) {
            Ok(Ok((ch, sr))) => {
                self.active_input_id = input_id.to_owned();
                self.active_channels = ch;
                self.active_sample_rate = sr;
                self.live_active = true;
                self.stop_tx = Some(stop_tx);
                self.status_message = format!("LIVE: {input_id} ({ch}ch @ {sr} Hz)");
                Ok(self.list_devices())
            }
            Ok(Err(msg)) => {
                self.active_input_id = NONE_DEVICE_ID.to_owned();
                self.status_message = format!("Audio error: {msg}");
                Err(msg)
            }
            Err(_) => {
                self.active_input_id = NONE_DEVICE_ID.to_owned();
                let msg = "Timed out opening audio input stream".to_owned();
                self.status_message = msg.clone();
                Err(msg)
            }
        }
    }

    pub fn list_devices(&self) -> AudioDeviceListDto {
        let host = cpal::default_host();
        let backend = format!("{:?}", host.id());
        let def_in = host.default_input_device().and_then(|d| d.name().ok());
        let def_out = host.default_output_device().and_then(|d| d.name().ok());

        let mut inputs = Vec::new();
        if let Ok(devs) = host.input_devices() {
            for dev in devs {
                if let Ok(name) = dev.name() {
                    let (ch, sr) = dev
                        .default_input_config()
                        .map(|c| (c.channels(), c.sample_rate().0))
                        .unwrap_or((2, 48_000));
                    inputs.push(AudioDeviceDto {
                        id: name.clone(),
                        is_default: def_in.as_deref() == Some(name.as_str()),
                        name,
                        channels: ch,
                        sample_rate: sr,
                        backend: backend.clone(),
                    });
                }
            }
        }
        inputs.push(AudioDeviceDto {
            id: VIRTUAL_DEVICE_ID.to_owned(),
            name: "Virtual Test Signal (Demo Simulator)".to_owned(),
            channels: 16,
            sample_rate: 48_000,
            is_default: false,
            backend: "Virtual".to_owned(),
        });

        let mut outputs = Vec::new();
        if let Ok(devs) = host.output_devices() {
            for dev in devs {
                if let Ok(name) = dev.name() {
                    let (ch, sr) = dev
                        .default_output_config()
                        .map(|c| (c.channels(), c.sample_rate().0))
                        .unwrap_or((2, 48_000));
                    outputs.push(AudioDeviceDto {
                        id: name.clone(),
                        is_default: def_out.as_deref() == Some(name.as_str()),
                        name,
                        channels: ch,
                        sample_rate: sr,
                        backend: backend.clone(),
                    });
                }
            }
        }

        AudioDeviceListDto {
            inputs,
            outputs,
            active_input: self.active_input_id.clone(),
            active_output: self.active_output_id.clone(),
            live_active: self.live_active,
            status_message: self.status_message.clone(),
        }
    }
}
