//! Live OS audio interface enumeration & real-time-safe capture via `cpal`
//! (Windows WASAPI / ASIO / Linux ALSA).
//!
//! Pipeline: `cpal` callback -> lock-free SPSC ring (`rtrb`) -> capture worker thread.
//! The callback only converts samples into a pre-allocated scratch buffer, updates the
//! lock-free meter tap, records callback timing and pushes whole frames into the ring.
//! Everything else (pre-roll ring, LTC decode, disk sink, Always-Record, bus monitor) runs
//! on the worker. Ring overflow is counted in [`CaptureHealth`] — never silently dropped.

use crate::live_dsp_bridge::{LiveDspTap, LiveLtcSnapshot, LtcAnchor};

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::{Deserialize, Serialize};

pub const VIRTUAL_DEVICE_ID: &str = "virtual";
pub const NONE_DEVICE_ID: &str = "none";

const DC_BLOCK_R: f32 = 0.995;
/// Seconds of audio the callback->worker ring can absorb if the worker stalls.
const CAPTURE_RING_SECS: usize = 4;
const JITTER_WINDOW: usize = 128;
const OPEN_TIMEOUT: Duration = Duration::from_secs(3);
/// Frames per chunk when handing the pre-roll buffer to the disk writer.
const PREROLL_CHUNK_FRAMES: usize = 4096;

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

/// Shared non-blocking sink slot (Always-Record safety tape).
pub type RecordSinkSlot = Arc<Mutex<Option<SyncSender<Vec<f32>>>>>;
pub type BusMonitorSlot = Arc<Mutex<Option<crossbeam_channel::Sender<(Vec<f32>, usize, u32)>>>>;

/// Lock-free per-channel live peak accumulator with 1-pole DC blocker written by the `cpal`
/// audio callback and read+cleared at 60fps by the UI meter emitter.
pub struct LiveMeterTap {
    peaks: Vec<AtomicU32>,
    dc_prev_x: Vec<AtomicU32>,
    dc_prev_y: Vec<AtomicU32>,
}

impl LiveMeterTap {
    pub fn new(max_channels: usize) -> Self {
        let zero = 0.0_f32.to_bits();
        let mk = || {
            (0..max_channels)
                .map(|_| AtomicU32::new(zero))
                .collect::<Vec<_>>()
        };
        Self {
            peaks: mk(),
            dc_prev_x: mk(),
            dc_prev_y: mk(),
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

/// Lock-free measurement of real OS audio callback inter-arrival jitter (DPC proxy).
pub struct CallbackTiming {
    origin: Instant,
    last_ns: AtomicU64,
    window: Vec<AtomicU32>,
    idx: AtomicUsize,
    peak_us: AtomicU32,
}

impl Default for CallbackTiming {
    fn default() -> Self {
        Self {
            origin: Instant::now(),
            last_ns: AtomicU64::new(0),
            window: (0..JITTER_WINDOW).map(|_| AtomicU32::new(0)).collect(),
            idx: AtomicUsize::new(0),
            peak_us: AtomicU32::new(0),
        }
    }
}

impl CallbackTiming {
    /// Real-time safe: atomics only.
    pub fn on_callback(&self, frames: usize, sample_rate: u32) {
        let now_ns = (self.origin.elapsed().as_nanos() as u64).max(1);
        let prev = self.last_ns.swap(now_ns, Ordering::Relaxed);
        if prev == 0 || frames == 0 || sample_rate == 0 {
            return;
        }
        let elapsed_us = now_ns.saturating_sub(prev) / 1_000;
        let expected_us = frames as u64 * 1_000_000 / u64::from(sample_rate);
        let jitter = elapsed_us.abs_diff(expected_us).min(50_000) as u32;
        let i = self.idx.fetch_add(1, Ordering::Relaxed) % JITTER_WINDOW;
        self.window[i].store(jitter, Ordering::Relaxed);
        self.peak_us.fetch_max(jitter, Ordering::Relaxed);
    }

    pub fn reset(&self) {
        self.last_ns.store(0, Ordering::Relaxed);
        self.idx.store(0, Ordering::Relaxed);
        self.peak_us.store(0, Ordering::Relaxed);
        for w in &self.window {
            w.store(0, Ordering::Relaxed);
        }
    }

    /// `(peak_us, p99_us)` over the measurement window.
    pub fn snapshot(&self) -> (u32, u32) {
        let filled = self.idx.load(Ordering::Relaxed).min(JITTER_WINDOW);
        if filled == 0 {
            return (0, 0);
        }
        let mut v: Vec<u32> = self.window[..filled]
            .iter()
            .map(|a| a.load(Ordering::Relaxed))
            .collect();
        v.sort_unstable();
        let p99 = v[((filled * 99) / 100).min(filled - 1)];
        (self.peak_us.load(Ordering::Relaxed), p99)
    }
}

/// Health counters shared by the callback, the worker, the stream error handler and the UI.
#[derive(Default)]
pub struct CaptureHealth {
    /// Samples discarded because the callback->worker ring was full.
    pub dropped_samples: AtomicU64,
    /// Set when the stream reports an error (device unplugged, driver reset ...).
    pub stream_failed: AtomicBool,
    pub stream_error: Mutex<Option<String>>,
    /// Set when the disk writer disappeared while the worker was still feeding it.
    pub record_sink_lost: AtomicBool,
    pub timing: CallbackTiming,
}

impl CaptureHealth {
    pub fn reset(&self) {
        self.dropped_samples.store(0, Ordering::Relaxed);
        self.stream_failed.store(false, Ordering::Relaxed);
        self.record_sink_lost.store(false, Ordering::Relaxed);
        if let Ok(mut g) = self.stream_error.lock() {
            *g = None;
        }
        self.timing.reset();
    }

    fn report_stream_error(&self, msg: String) {
        self.stream_failed.store(true, Ordering::Relaxed);
        if let Ok(mut g) = self.stream_error.lock() {
            *g = Some(msg);
        }
    }
}

/// Live telemetry for the meter emitter / banners.
#[derive(Debug, Clone)]
pub struct AudioTelemetry {
    pub dpc_peak_us: u32,
    pub dpc_p99_us: u32,
    pub dpc_severity: &'static str,
    pub dropped_samples: u64,
    pub stream_error: Option<String>,
    pub record_sink_lost: bool,
    pub ltc: LiveLtcSnapshot,
}

/// Result of attaching the disk writer to the live capture stream.
#[derive(Debug, Clone)]
pub struct RecordAttachInfo {
    /// Frames of pre-roll handed to the writer ahead of live audio.
    pub preroll_frames: u64,
    /// Absolute capture frame of the first sample in the file.
    pub start_abs_frame: u64,
    /// Absolute capture frame at the moment of attach (== start + pre-roll).
    pub now_abs_frame: u64,
    pub sample_rate: u32,
    pub ltc_anchor: Option<LtcAnchor>,
}

enum WorkerCmd {
    AttachRecord {
        tx: SyncSender<Vec<f32>>,
        preroll_secs: u32,
        reply: Sender<RecordAttachInfo>,
    },
    DetachRecord {
        reply: Sender<()>,
    },
}

/// Everything needed to open a capture stream without holding the engine lock.
pub struct OpenRequest {
    input_id: String,
    output_id: String,
    desired_sample_rate: u32,
    tap: Arc<LiveMeterTap>,
    live_dsp: Arc<LiveDspTap>,
    health: Arc<CaptureHealth>,
    ar_sink: RecordSinkSlot,
    bus_slot: BusMonitorSlot,
}

/// A successfully opened capture stream, ready to be installed into the session.
pub struct OpenedStream {
    input_id: String,
    output_id: String,
    channels: usize,
    sample_rate: u32,
    warning: Option<String>,
    stop_tx: Sender<()>,
    cmd_tx: Sender<WorkerCmd>,
}

/// Holds an active `cpal` input stream on a dedicated thread so `DesktopEngine` stays `Send`.
pub struct LiveAudioSession {
    pub active_input_id: String,
    pub active_output_id: String,
    pub active_channels: usize,
    pub active_sample_rate: u32,
    pub live_active: bool,
    /// True while a device open is in flight (outside the engine lock).
    pub opening: bool,
    pub status_message: String,
    pub tap: Arc<LiveMeterTap>,
    pub live_dsp: Arc<LiveDspTap>,
    pub health: Arc<CaptureHealth>,
    always_rec_sink: RecordSinkSlot,
    bus_monitor_tx: BusMonitorSlot,
    stop_tx: Option<Sender<()>>,
    cmd_tx: Option<Sender<WorkerCmd>>,
}

impl LiveAudioSession {
    pub fn new(max_channels: usize) -> Self {
        Self {
            active_input_id: NONE_DEVICE_ID.to_owned(),
            active_output_id: NONE_DEVICE_ID.to_owned(),
            active_channels: 0,
            active_sample_rate: 48_000,
            live_active: false,
            opening: false,
            status_message: "No audio interface selected — open Settings -> Audio Engine".into(),
            tap: Arc::new(LiveMeterTap::new(max_channels)),
            live_dsp: Arc::new(LiveDspTap::new(None)),
            health: Arc::new(CaptureHealth::default()),
            always_rec_sink: Arc::new(Mutex::new(None)),
            bus_monitor_tx: Arc::new(Mutex::new(None)),
            stop_tx: None,
            cmd_tx: None,
        }
    }

    pub fn set_bus_monitor_tx(
        &self,
        tx: Option<crossbeam_channel::Sender<(Vec<f32>, usize, u32)>>,
    ) {
        if let Ok(mut guard) = self.bus_monitor_tx.lock() {
            *guard = tx;
        }
    }

    pub fn set_always_rec_sink(&self, sink: Option<SyncSender<Vec<f32>>>) {
        if let Ok(mut guard) = self.always_rec_sink.lock() {
            *guard = sink;
        }
    }

    /// Attach the disk writer: the worker first hands over `preroll_secs` of buffered audio,
    /// then forwards every subsequent block — seamless, frame-aligned, no gap or overlap.
    /// Returns `None` if no live stream is running.
    pub fn attach_record(
        &self,
        tx: SyncSender<Vec<f32>>,
        preroll_secs: u32,
    ) -> Option<RecordAttachInfo> {
        let cmd_tx = self.cmd_tx.as_ref()?;
        let (reply, reply_rx) = mpsc::channel();
        cmd_tx
            .send(WorkerCmd::AttachRecord {
                tx,
                preroll_secs,
                reply,
            })
            .ok()?;
        reply_rx.recv_timeout(Duration::from_secs(5)).ok()
    }

    /// Detach the disk writer after flushing everything already captured into it.
    pub fn detach_record(&self) {
        if let Some(cmd_tx) = self.cmd_tx.as_ref() {
            let (reply, reply_rx) = mpsc::channel();
            if cmd_tx.send(WorkerCmd::DetachRecord { reply }).is_ok() {
                let _ = reply_rx.recv_timeout(Duration::from_secs(5));
            }
        }
    }

    pub fn stop_stream(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        self.cmd_tx = None;
        self.live_active = false;
        self.active_channels = 0;
        self.tap.reset();
    }

    /// Stop the current stream and prepare an open request (call under the engine lock).
    /// Returns `Ok(None)` for `"none"` / `"virtual"` which complete immediately.
    pub fn prepare_open(
        &mut self,
        input_id: &str,
        output_id: &str,
        desired_sample_rate: u32,
    ) -> Option<OpenRequest> {
        self.stop_stream();
        self.active_output_id = output_id.to_owned();

        if input_id == NONE_DEVICE_ID || input_id.is_empty() {
            self.active_input_id = NONE_DEVICE_ID.to_owned();
            self.status_message = "Idle — select an audio input interface".into();
            return None;
        }
        if input_id == VIRTUAL_DEVICE_ID {
            self.active_input_id = VIRTUAL_DEVICE_ID.to_owned();
            self.status_message = "Virtual Test Signal Simulator (Demo Mode)".into();
            return None;
        }
        self.opening = true;
        self.health.reset();
        Some(OpenRequest {
            input_id: input_id.to_owned(),
            output_id: output_id.to_owned(),
            desired_sample_rate,
            tap: Arc::clone(&self.tap),
            live_dsp: Arc::clone(&self.live_dsp),
            health: Arc::clone(&self.health),
            ar_sink: Arc::clone(&self.always_rec_sink),
            bus_slot: Arc::clone(&self.bus_monitor_tx),
        })
    }

    /// Install the result of [`open_capture`] (call under the engine lock).
    pub fn install(&mut self, res: Result<OpenedStream, String>) -> Result<(), String> {
        self.opening = false;
        match res {
            Ok(s) => {
                // A newer selection may have raced us; never leak an orphan stream.
                self.stop_stream();
                self.active_input_id = s.input_id.clone();
                self.active_output_id = s.output_id;
                self.active_channels = s.channels;
                self.active_sample_rate = s.sample_rate;
                self.live_active = true;
                self.stop_tx = Some(s.stop_tx);
                self.cmd_tx = Some(s.cmd_tx);
                self.status_message = match s.warning {
                    Some(w) => format!(
                        "LIVE: {} ({}ch @ {} Hz) — {w}",
                        s.input_id, s.channels, s.sample_rate
                    ),
                    None => format!(
                        "LIVE: {} ({}ch @ {} Hz)",
                        s.input_id, s.channels, s.sample_rate
                    ),
                };
                Ok(())
            }
            Err(msg) => {
                self.active_input_id = NONE_DEVICE_ID.to_owned();
                self.status_message = format!("Audio error: {msg}");
                Err(msg)
            }
        }
    }

    /// Synchronous convenience (tests / non-UI callers): prepare + open + install.
    pub fn select_devices(
        &mut self,
        input_id: &str,
        output_id: &str,
        desired_sample_rate: u32,
    ) -> Result<AudioDeviceListDto, String> {
        if let Some(req) = self.prepare_open(input_id, output_id, desired_sample_rate) {
            let res = open_capture(req);
            self.install(res)?;
        }
        Ok(self.list_devices())
    }

    pub fn telemetry(&self) -> AudioTelemetry {
        let (peak, p99) = if self.live_active {
            self.health.timing.snapshot()
        } else {
            (0, 0)
        };
        let severity = if p99 >= 1000 || peak >= 2000 {
            "RED"
        } else if p99 >= 500 || peak >= 1000 {
            "AMBER"
        } else {
            "GREEN"
        };
        AudioTelemetry {
            dpc_peak_us: peak,
            dpc_p99_us: p99,
            dpc_severity: severity,
            dropped_samples: self.health.dropped_samples.load(Ordering::Relaxed),
            stream_error: if self.health.stream_failed.load(Ordering::Relaxed) {
                self.health
                    .stream_error
                    .lock()
                    .ok()
                    .and_then(|g| g.clone())
                    .or_else(|| Some("audio stream error".into()))
            } else {
                None
            },
            record_sink_lost: self.health.record_sink_lost.load(Ordering::Relaxed),
            ltc: self.live_dsp.ltc_snapshot(),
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

/// Real-time capture state owned by the `cpal` callback closure.
struct RtCapture {
    producer: rtrb::Producer<f32>,
    scratch: Vec<f32>,
    tap: Arc<LiveMeterTap>,
    health: Arc<CaptureHealth>,
    channels: usize,
    sample_rate: u32,
}

impl RtCapture {
    #[inline]
    fn process<T: Copy>(&mut self, data: &[T], conv: fn(T) -> f32) {
        let ch = self.channels.max(1);
        self.health
            .timing
            .on_callback(data.len() / ch, self.sample_rate);
        if self.scratch.len() < data.len() {
            // Only if the driver delivers a larger buffer than pre-allocated (rare).
            self.scratch.resize(data.len(), 0.0);
        }
        let n = data.len() - data.len() % ch;
        let buf = &mut self.scratch[..n];
        for (d, &s) in buf.iter_mut().zip(data.iter()) {
            let v = conv(s);
            *d = if v.is_finite() { v } else { 0.0 };
        }
        self.tap.push_interleaved_f32(buf, ch);
        let free = self.producer.slots();
        let fit = n.min(free - free % ch);
        if fit < n {
            self.health
                .dropped_samples
                .fetch_add((n - fit) as u64, Ordering::Relaxed);
        }
        if fit > 0 {
            let _ = self.producer.push_entire_slice(&buf[..fit]);
        }
    }
}

fn build_capture_stream<T>(
    dev: &cpal::Device,
    cfg: &cpal::StreamConfig,
    mut rt: RtCapture,
    conv: fn(T) -> f32,
    health: Arc<CaptureHealth>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: cpal::SizedSample + Copy + Send + 'static,
{
    dev.build_input_stream(
        cfg,
        move |data: &[T], _| rt.process(data, conv),
        move |err| {
            eprintln!("resonate-desktop audio input error: {err}");
            health.report_stream_error(err.to_string());
        },
        None,
    )
}

fn conv_f32(s: f32) -> f32 {
    s
}
fn conv_i16(s: i16) -> f32 {
    f32::from(s) / 32_768.0
}
fn conv_u16(s: u16) -> f32 {
    (f32::from(s) - 32_768.0) / 32_768.0
}
fn conv_i32(s: i32) -> f32 {
    (f64::from(s) / 2_147_483_648.0) as f32
}
fn conv_u32(s: u32) -> f32 {
    ((f64::from(s) - 2_147_483_648.0) / 2_147_483_648.0) as f32
}
fn conv_f64(s: f64) -> f32 {
    s as f32
}

/// Choose a capture config at `desired_sr` if the device supports it, else the default.
fn pick_input_config(
    dev: &cpal::Device,
    desired_sr: u32,
) -> Result<(cpal::SupportedStreamConfig, Option<String>), String> {
    let default = dev
        .default_input_config()
        .map_err(|e| format!("Default input config error: {e}"))?;
    if default.sample_rate().0 == desired_sr {
        return Ok((default, None));
    }
    if let Ok(ranges) = dev.supported_input_configs() {
        let default_fmt = default.sample_format();
        let best = ranges
            .filter(|r| r.min_sample_rate().0 <= desired_sr && desired_sr <= r.max_sample_rate().0)
            .max_by_key(|r| (r.channels(), r.sample_format() == default_fmt));
        if let Some(r) = best {
            return Ok((r.with_sample_rate(cpal::SampleRate(desired_sr)), None));
        }
    }
    let actual = default.sample_rate().0;
    Ok((
        default,
        Some(format!(
            "device does not offer {desired_sr} Hz, running at {actual} Hz"
        )),
    ))
}

/// Open a capture stream (blocking up to 3 s). Must NOT be called with the engine lock held.
pub fn open_capture(req: OpenRequest) -> Result<OpenedStream, String> {
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(usize, u32, Option<String>), String>>();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
    let OpenRequest {
        input_id,
        output_id,
        desired_sample_rate,
        tap,
        live_dsp,
        health,
        ar_sink,
        bus_slot,
    } = req;
    let target_id = input_id.clone();

    std::thread::spawn(move || {
        let host = active_cpal_host();
        let Some(dev) = find_device(&host, &target_id, true) else {
            let _ = ready_tx.send(Err(format!("Input device not found: {target_id}")));
            return;
        };
        let (cfg, warning) = match pick_input_config(&dev, desired_sample_rate) {
            Ok(v) => v,
            Err(e) => {
                let _ = ready_tx.send(Err(e));
                return;
            }
        };
        let ch = (cfg.channels() as usize).max(1);
        let sr = cfg.sample_rate().0;
        live_dsp.configure_stream(ch, sr);
        tap.reset();
        let (producer, consumer) =
            rtrb::RingBuffer::<f32>::new(ch * sr as usize * CAPTURE_RING_SECS);
        let rt = RtCapture {
            producer,
            scratch: vec![0.0; ch * 16_384],
            tap: Arc::clone(&tap),
            health: Arc::clone(&health),
            channels: ch,
            sample_rate: sr,
        };
        let stream_cfg: cpal::StreamConfig = cfg.clone().into();
        let h = Arc::clone(&health);
        let stream_res = match cfg.sample_format() {
            cpal::SampleFormat::F32 => build_capture_stream(&dev, &stream_cfg, rt, conv_f32, h),
            cpal::SampleFormat::I16 => build_capture_stream(&dev, &stream_cfg, rt, conv_i16, h),
            cpal::SampleFormat::U16 => build_capture_stream(&dev, &stream_cfg, rt, conv_u16, h),
            cpal::SampleFormat::I32 => build_capture_stream(&dev, &stream_cfg, rt, conv_i32, h),
            cpal::SampleFormat::U32 => build_capture_stream(&dev, &stream_cfg, rt, conv_u32, h),
            cpal::SampleFormat::F64 => build_capture_stream(&dev, &stream_cfg, rt, conv_f64, h),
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
        let worker_dsp = Arc::clone(&live_dsp);
        let worker_health = Arc::clone(&health);
        let worker = std::thread::spawn(move || {
            run_capture_worker(
                consumer,
                ch,
                sr,
                worker_dsp,
                ar_sink,
                bus_slot,
                worker_health,
                cmd_rx,
            )
        });
        if let Err(e) = stream.play() {
            let _ = ready_tx.send(Err(format!("Failed to start audio stream: {e}")));
            return;
        }
        if ready_tx.send(Ok((ch, sr, warning))).is_err() {
            // Caller timed out and gave up; close immediately.
            return;
        }
        let _ = stop_rx.recv();
        drop(stream);
        let _ = worker.join();
    });

    match ready_rx.recv_timeout(OPEN_TIMEOUT) {
        Ok(Ok((channels, sample_rate, warning))) => Ok(OpenedStream {
            input_id,
            output_id,
            channels,
            sample_rate,
            warning,
            stop_tx,
            cmd_tx,
        }),
        Ok(Err(msg)) => Err(msg),
        Err(_) => Err("Timed out opening audio input stream".to_owned()),
    }
}

/// Pull every whole frame currently in the ring into `block`. Returns frames moved.
fn drain_ring(cons: &mut rtrb::Consumer<f32>, ch: usize, block: &mut Vec<f32>) -> usize {
    let avail = cons.slots();
    let n = avail - avail % ch;
    block.clear();
    if n == 0 {
        return 0;
    }
    if let Ok(chunk) = cons.read_chunk(n) {
        let (a, b) = chunk.as_slices();
        block.extend_from_slice(a);
        block.extend_from_slice(b);
        chunk.commit_all();
    }
    block.len() / ch
}

struct WorkerSinks {
    record_tx: Option<SyncSender<Vec<f32>>>,
    ar_sink: RecordSinkSlot,
    bus_slot: BusMonitorSlot,
    health: Arc<CaptureHealth>,
}

impl WorkerSinks {
    fn process(&mut self, live_dsp: &LiveDspTap, block: &[f32], ch: usize, sr: u32) {
        if block.is_empty() {
            return;
        }
        live_dsp.push_block(block);
        if let Some(tx) = self.record_tx.as_ref() {
            // Blocking: back-pressure lands in the capture ring where overflow is counted.
            if tx.send(block.to_vec()).is_err() {
                self.record_tx = None;
                self.health.record_sink_lost.store(true, Ordering::Relaxed);
            }
        }
        if let Ok(g) = self.ar_sink.lock() {
            if let Some(tx) = g.as_ref() {
                let _ = tx.try_send(block.to_vec());
            }
        }
        if let Ok(g) = self.bus_slot.lock() {
            if let Some(tx) = g.as_ref() {
                if !tx.is_full() {
                    let _ = tx.try_send((block.to_vec(), ch, sr));
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_capture_worker(
    mut cons: rtrb::Consumer<f32>,
    ch: usize,
    sample_rate: u32,
    live_dsp: Arc<LiveDspTap>,
    ar_sink: RecordSinkSlot,
    bus_slot: BusMonitorSlot,
    health: Arc<CaptureHealth>,
    cmd_rx: Receiver<WorkerCmd>,
) {
    let mut block: Vec<f32> = Vec::with_capacity(ch * 8192);
    let mut sinks = WorkerSinks {
        record_tx: None,
        ar_sink,
        bus_slot,
        health,
    };
    loop {
        let moved = drain_ring(&mut cons, ch, &mut block);
        if moved > 0 {
            sinks.process(&live_dsp, &block, ch, sample_rate);
        }
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                WorkerCmd::AttachRecord {
                    tx,
                    preroll_secs,
                    reply,
                } => {
                    let (pre, _, _) = live_dsp.snapshot_last_secs(preroll_secs);
                    let preroll_frames = (pre.len() / ch) as u64;
                    let now_abs = live_dsp.abs_frames();
                    let mut ok = true;
                    for chunk in pre.chunks(ch * PREROLL_CHUNK_FRAMES) {
                        if tx.send(chunk.to_vec()).is_err() {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        sinks.record_tx = Some(tx);
                    }
                    let _ = reply.send(RecordAttachInfo {
                        preroll_frames,
                        start_abs_frame: now_abs.saturating_sub(preroll_frames),
                        now_abs_frame: now_abs,
                        sample_rate,
                        ltc_anchor: live_dsp.ltc_snapshot().anchor,
                    });
                }
                WorkerCmd::DetachRecord { reply } => {
                    // Flush everything already captured into the take before detaching.
                    if drain_ring(&mut cons, ch, &mut block) > 0 {
                        sinks.process(&live_dsp, &block, ch, sample_rate);
                    }
                    sinks.record_tx = None;
                    let _ = reply.send(());
                }
            }
        }
        if moved == 0 {
            if cons.is_abandoned() && cons.slots() < ch {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// Stable, unique device IDs: the device name, with ` (2)`, ` (3)` … appended for duplicates.
pub fn unique_device_ids(names: &[String]) -> Vec<String> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    names
        .iter()
        .map(|n| {
            let c = seen.entry(n.as_str()).or_insert(0);
            *c += 1;
            if *c == 1 {
                n.clone()
            } else {
                format!("{n} ({c})")
            }
        })
        .collect()
}

fn named_devices(host: &cpal::Host, input: bool) -> Vec<(String, String, cpal::Device)> {
    let iter: Box<dyn Iterator<Item = cpal::Device>> = if input {
        match host.input_devices() {
            Ok(it) => Box::new(it),
            Err(_) => return Vec::new(),
        }
    } else {
        match host.output_devices() {
            Ok(it) => Box::new(it),
            Err(_) => return Vec::new(),
        }
    };
    let devs: Vec<(String, cpal::Device)> = iter
        .enumerate()
        .map(|(i, d)| (d.name().unwrap_or_else(|_| format!("Device {i}")), d))
        .collect();
    let names: Vec<String> = devs.iter().map(|(n, _)| n.clone()).collect();
    unique_device_ids(&names)
        .into_iter()
        .zip(devs)
        .map(|(id, (name, d))| (id, name, d))
        .collect()
}

/// Find an input (or output) device by the unique ID produced by [`unique_device_ids`].
pub fn find_device(host: &cpal::Host, id: &str, input: bool) -> Option<cpal::Device> {
    named_devices(host, input)
        .into_iter()
        .find(|(dev_id, _, _)| dev_id == id)
        .map(|(_, _, d)| d)
}

/// Enumerate input (or output) devices as DTOs with unique IDs.
pub fn enumerate_devices(host: &cpal::Host, input: bool, id_prefix: &str) -> Vec<AudioDeviceDto> {
    let backend = format!("{:?}", host.id());
    let def = if input {
        host.default_input_device()
    } else {
        host.default_output_device()
    }
    .and_then(|d| d.name().ok());
    let mut marked_default = false;
    named_devices(host, input)
        .into_iter()
        .map(|(id, name, dev)| {
            let cfg = if input {
                dev.default_input_config()
            } else {
                dev.default_output_config()
            };
            let (ch, sr) = cfg
                .map(|c| (c.channels(), c.sample_rate().0))
                .unwrap_or((2, 48_000));
            let is_default = !marked_default && def.as_deref() == Some(name.as_str());
            marked_default |= is_default;
            AudioDeviceDto {
                id: format!("{id_prefix}{id}"),
                is_default,
                name: id,
                channels: ch,
                sample_rate: sr,
                backend: backend.clone(),
            }
        })
        .collect()
}

/// Enumerate OS audio interfaces without holding `SharedEngine` mutex (safe off UI thread).
pub fn enumerate_cpal_devices(
    active_input: String,
    active_output: String,
    live_active: bool,
    status_message: String,
) -> AudioDeviceListDto {
    let host = active_cpal_host();
    let mut inputs = enumerate_devices(&host, true, "");
    inputs.push(AudioDeviceDto {
        id: VIRTUAL_DEVICE_ID.to_owned(),
        name: "Virtual Test Signal (Demo Simulator)".to_owned(),
        channels: 16,
        sample_rate: 48_000,
        is_default: false,
        backend: "Virtual".to_owned(),
    });
    let outputs = enumerate_devices(&host, false, "");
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_device_names_get_unique_ids() {
        let names = vec![
            "USB Audio".to_owned(),
            "Mic".to_owned(),
            "USB Audio".to_owned(),
            "USB Audio".to_owned(),
        ];
        assert_eq!(
            unique_device_ids(&names),
            vec!["USB Audio", "Mic", "USB Audio (2)", "USB Audio (3)"]
        );
    }

    #[test]
    fn callback_timing_reports_peak_and_p99() {
        let t = CallbackTiming::default();
        assert_eq!(t.snapshot(), (0, 0));
        t.on_callback(480, 48_000);
        std::thread::sleep(Duration::from_millis(30));
        t.on_callback(480, 48_000);
        let (peak, p99) = t.snapshot();
        assert!(peak >= 15_000, "peak {peak}");
        assert_eq!(peak, p99);
        t.reset();
        assert_eq!(t.snapshot(), (0, 0));
    }

    fn worker_fixture(
        ch: usize,
    ) -> (
        rtrb::Producer<f32>,
        Sender<WorkerCmd>,
        Arc<LiveDspTap>,
        std::thread::JoinHandle<()>,
    ) {
        let (prod, cons) = rtrb::RingBuffer::<f32>::new(ch * 48_000);
        let dsp = Arc::new(LiveDspTap::new(None));
        dsp.configure_stream(ch, 48_000);
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let d = Arc::clone(&dsp);
        let h = std::thread::spawn(move || {
            run_capture_worker(
                cons,
                ch,
                48_000,
                d,
                Arc::new(Mutex::new(None)),
                Arc::new(Mutex::new(None)),
                Arc::new(CaptureHealth::default()),
                cmd_rx,
            )
        });
        (prod, cmd_tx, dsp, h)
    }

    /// Pre-roll + live audio must arrive as one contiguous, frame-aligned stream for
    /// channel counts that do not divide the chunk size (regression: channel rotation).
    #[test]
    fn preroll_handoff_is_contiguous_and_frame_aligned_for_odd_channel_counts() {
        for ch in [1usize, 2, 6, 10, 12] {
            let (mut prod, cmd_tx, dsp, h) = worker_fixture(ch);
            // Sample value encodes (frame index * 100 + channel) so misalignment is detectable.
            let mut frame_idx = 0u64;
            let mut push_frames = |prod: &mut rtrb::Producer<f32>, n: usize| {
                let mut v = Vec::with_capacity(n * ch);
                for _ in 0..n {
                    for c in 0..ch {
                        v.push((frame_idx * 100 + c as u64) as f32);
                    }
                    frame_idx += 1;
                }
                while prod.push_entire_slice(&v).is_err() {
                    std::thread::sleep(Duration::from_millis(1));
                }
            };
            for _ in 0..30 {
                push_frames(&mut prod, 1000);
            }
            while dsp.abs_frames() < 30_000 {
                std::thread::sleep(Duration::from_millis(1));
            }
            let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(1024);
            let (reply, reply_rx) = mpsc::channel();
            cmd_tx
                .send(WorkerCmd::AttachRecord {
                    tx,
                    preroll_secs: 1,
                    reply,
                })
                .expect("attach");
            let info = reply_rx.recv().expect("reply");
            assert_eq!(info.preroll_frames, 30_000);
            assert_eq!(info.start_abs_frame, 0);
            for _ in 0..7 {
                push_frames(&mut prod, 777);
            }
            let (dreply, dreply_rx) = mpsc::channel();
            // Let the worker drain what we pushed, then detach.
            std::thread::sleep(Duration::from_millis(50));
            cmd_tx
                .send(WorkerCmd::DetachRecord { reply: dreply })
                .expect("detach");
            dreply_rx.recv().expect("detached");
            let got: Vec<f32> = rx.try_iter().flatten().collect();
            assert_eq!(got.len() % ch, 0, "ch={ch}");
            assert_eq!(got.len() / ch, 30_000 + 7 * 777, "ch={ch}");
            for (i, frame) in got.chunks_exact(ch).enumerate() {
                for (c, &s) in frame.iter().enumerate() {
                    assert_eq!(s, (i as u64 * 100 + c as u64) as f32, "ch={ch} frame={i}");
                }
            }
            drop(prod);
            drop(cmd_tx);
            let _ = h.join();
        }
    }
}
