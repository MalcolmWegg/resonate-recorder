//! Live OS audio interface enumeration & lock-free capture via `cpal` (Windows WASAPI / Linux).

use crate::live_dsp_bridge::LiveDspTap;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::{Deserialize, Serialize};

pub const VIRTUAL_DEVICE_ID: &str = "virtual";
pub const NONE_DEVICE_ID: &str = "none";

const DC_BLOCK_R: f32 = 0.995;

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

/// Shared non-blocking recording sink slot populated while recording is active.
pub type RecordSinkSlot = Arc<Mutex<Option<SyncSender<Vec<f32>>>>>;
pub type BusMonitorSlot = Arc<Mutex<Option<crossbeam_channel::Sender<(Vec<f32>, usize)>>>>;

/// Lock-free per-channel live peak accumulator with 1-pole DC blocker written by the `cpal`
/// audio callback and read+cleared at 60fps by the UI meter emitter.
pub struct LiveMeterTap {
    peaks: Vec<AtomicU32>,
    dc_prev_x: Vec<AtomicU32>,
    dc_prev_y: Vec<AtomicU32>,
}

impl LiveMeterTap {
    pub fn new(max_channels: usize) -> Self {
        let mut peaks = Vec::with_capacity(max_channels);
        let mut dc_prev_x = Vec::with_capacity(max_channels);
        let mut dc_prev_y = Vec::with_capacity(max_channels);
        let zero = 0.0_f32.to_bits();
        for _ in 0..max_channels {
            peaks.push(AtomicU32::new(zero));
            dc_prev_x.push(AtomicU32::new(zero));
            dc_prev_y.push(AtomicU32::new(zero));
        }
        Self {
            peaks,
            dc_prev_x,
            dc_prev_y,
        }
    }

    /// Reset DC blocker state and stored peaks when opening or closing a stream.
    pub fn reset(&self) {
        let zero = 0.0_f32.to_bits();
        for ch in 0..self.peaks.len() {
            self.peaks[ch].store(zero, Ordering::Relaxed);
            self.dc_prev_x[ch].store(zero, Ordering::Relaxed);
            self.dc_prev_y[ch].store(zero, Ordering::Relaxed);
        }
    }

    /// Called on the real-time `cpal` callback thread — zero allocations, zero locks.
    /// Applies a per-channel 1-pole DC blocker (`y = x - prev_x + 0.995 * prev_y`) before
    /// taking `y.abs()` so USB/WASAPI DC offset never pins meters.
    pub fn push_interleaved_f32(&self, data: &[f32], channels: usize) {
        if channels == 0 {
            return;
        }
        let limit = channels.min(self.peaks.len());
        for frame in data.chunks_exact(channels) {
            for (ch, &raw_sample) in frame.iter().take(limit).enumerate() {
                let x = if raw_sample.is_finite() {
                    raw_sample
                } else {
                    0.0
                };
                let prev_x = f32::from_bits(self.dc_prev_x[ch].load(Ordering::Relaxed));
                let prev_y = f32::from_bits(self.dc_prev_y[ch].load(Ordering::Relaxed));
                let y_raw = x - prev_x + DC_BLOCK_R * prev_y;
                let y = if y_raw.is_finite() { y_raw } else { 0.0 };
                self.dc_prev_x[ch].store(x.to_bits(), Ordering::Relaxed);
                self.dc_prev_y[ch].store(y.to_bits(), Ordering::Relaxed);

                let mag = y.abs();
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

fn forward_to_record_sink(sink: &RecordSinkSlot, samples: &[f32]) {
    if !samples.is_empty() {
        if let Ok(guard) = sink.try_lock() {
            if let Some(tx) = guard.as_ref() { let _ = tx.try_send(samples.to_vec()); }
        }
    }
}

fn forward_to_bus_monitor(slot: &BusMonitorSlot, samples: &[f32], ch: usize) {
    if !samples.is_empty() && ch > 0 {
        if let Ok(guard) = slot.try_lock() {
            if let Some(tx) = guard.as_ref() { let _ = tx.try_send((samples.to_vec(), ch)); }
        }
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
    pub live_dsp: Arc<LiveDspTap>,
    record_sink: RecordSinkSlot,
    always_rec_sink: RecordSinkSlot,
    bus_monitor_tx: BusMonitorSlot,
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
            live_dsp: Arc::new(LiveDspTap::new(15)),
            record_sink: Arc::new(Mutex::new(None)),
            always_rec_sink: Arc::new(Mutex::new(None)),
            bus_monitor_tx: Arc::new(Mutex::new(None)),
            stop_tx: None,
        }
    }

    /// Attach or detach the bounded disk-writer channel fed by the real-time capture callback.
    pub fn set_record_sink(&self, tx: Option<SyncSender<Vec<f32>>>) {
        if let Ok(mut guard) = self.record_sink.lock() {
            *guard = tx;
        }
    }

    pub fn set_bus_monitor_tx(&self, tx: Option<crossbeam_channel::Sender<(Vec<f32>, usize)>>) {
        if let Ok(mut guard) = self.bus_monitor_tx.lock() { *guard = tx; }
    }

    pub fn set_always_rec_sink(&self, sink: Option<SyncSender<Vec<f32>>>) {
        if let Ok(mut guard) = self.always_rec_sink.lock() {
            *guard = sink;
        }
    }

    pub fn stop_stream(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        self.live_active = false;
        self.active_channels = 0;
        self.tap.reset();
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
        let live_dsp = Arc::clone(&self.live_dsp);
        let sink = Arc::clone(&self.record_sink);
        let ar_sink = Arc::clone(&self.always_rec_sink);
        let bus_slot = Arc::clone(&self.bus_monitor_tx);
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(usize, u32), String>>();
        let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();

        std::thread::spawn(move || {
            let host = active_cpal_host();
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
            live_dsp.configure_stream(ch, sr);
            let stream_cfg: cpal::StreamConfig = cfg.clone().into();
            let err_fn = |err| eprintln!("resonate-desktop audio input error: {err}");
            let stream_res = match cfg.sample_format() {
                cpal::SampleFormat::F32 => dev.build_input_stream(
                    &stream_cfg,
                    move |data: &[f32], _| {
                        tap.push_interleaved_f32(data, ch);
                        live_dsp.push_callback(data, ch, sr);
                        forward_to_record_sink(&sink, data);
                        forward_to_record_sink(&ar_sink, data);
                        forward_to_bus_monitor(&bus_slot, data, ch);
                    },
                    err_fn,
                    None,
                ),
                cpal::SampleFormat::I16 => dev.build_input_stream(
                    &stream_cfg,
                    move |data: &[i16], _| {
                        let mut converted = Vec::with_capacity(data.len());
                        for &src in data {
                            converted.push(src as f32 / 32768.0);
                        }
                        tap.push_interleaved_f32(&converted, ch);
                        live_dsp.push_callback(&converted, ch, sr);
                        forward_to_record_sink(&sink, &converted);
                        forward_to_record_sink(&ar_sink, &converted);
                        forward_to_bus_monitor(&bus_slot, &converted, ch);
                    },
                    err_fn,
                    None,
                ),
                cpal::SampleFormat::U16 => dev.build_input_stream(
                    &stream_cfg,
                    move |data: &[u16], _| {
                        let mut converted = Vec::with_capacity(data.len());
                        for &src in data {
                            converted.push((src as f32 - 32768.0) / 32768.0);
                        }
                        tap.push_interleaved_f32(&converted, ch);
                        live_dsp.push_callback(&converted, ch, sr);
                        forward_to_record_sink(&sink, &converted);
                        forward_to_record_sink(&ar_sink, &converted);
                        forward_to_bus_monitor(&bus_slot, &converted, ch);
                    },
                    err_fn,
                    None,
                ),
                cpal::SampleFormat::I32 => dev.build_input_stream(
                    &stream_cfg,
                    move |data: &[i32], _| {
                        let converted: Vec<f32> = data.iter().map(|&s| (s as f64 / 2_147_483_648.0) as f32).collect();
                        tap.push_interleaved_f32(&converted, ch);
                        live_dsp.push_callback(&converted, ch, sr);
                        forward_to_record_sink(&sink, &converted);
                        forward_to_record_sink(&ar_sink, &converted);
                        forward_to_bus_monitor(&bus_slot, &converted, ch);
                    },
                    err_fn,
                    None,
                ),
                cpal::SampleFormat::U32 => dev.build_input_stream(
                    &stream_cfg,
                    move |data: &[u32], _| {
                        let converted: Vec<f32> = data.iter().map(|&s| ((s as f64 - 2_147_483_648.0) / 2_147_483_648.0) as f32).collect();
                        tap.push_interleaved_f32(&converted, ch);
                        live_dsp.push_callback(&converted, ch, sr);
                        forward_to_record_sink(&sink, &converted);
                        forward_to_record_sink(&ar_sink, &converted);
                        forward_to_bus_monitor(&bus_slot, &converted, ch);
                    },
                    err_fn,
                    None,
                ),
                cpal::SampleFormat::F64 => dev.build_input_stream(
                    &stream_cfg,
                    move |data: &[f64], _| {
                        let converted: Vec<f32> = data.iter().map(|&s| s as f32).collect();
                        tap.push_interleaved_f32(&converted, ch);
                        live_dsp.push_callback(&converted, ch, sr);
                        forward_to_record_sink(&sink, &converted);
                        forward_to_record_sink(&ar_sink, &converted);
                        forward_to_bus_monitor(&bus_slot, &converted, ch);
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

    pub fn device_status_tuple(&self) -> (String, String, bool, String) {
        (
            self.active_input_id.clone(),
            self.active_output_id.clone(),
            self.live_active,
            self.status_message.clone(),
        )
    }

    pub fn list_devices(&self) -> AudioDeviceListDto {
        let (a_in, a_out, live, msg) = self.device_status_tuple();
        enumerate_cpal_devices(a_in, a_out, live, msg)
    }
}

/// Enumerate OS audio interfaces without holding `SharedEngine` mutex (safe off UI thread).
pub fn enumerate_cpal_devices(
    active_input: String,
    active_output: String,
    live_active: bool,
    status_message: String,
) -> AudioDeviceListDto {
    let host = active_cpal_host();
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
        active_input,
        active_output,
        live_active,
        status_message,
    }
}

pub fn active_cpal_host() -> cpal::Host {
    #[cfg(feature = "asio")]
    {
        if let Ok(asio) = cpal::host_from_id(cpal::HostId::Asio) {
            return asio;
        }
    }
    cpal::default_host()
}
