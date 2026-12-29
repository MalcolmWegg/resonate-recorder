//! Live OS audio interface enumeration & real-time-safe capture via `cpal`
//! (Windows WASAPI / ASIO / Linux ALSA).
//!
//! Pipeline: `cpal` callback -> lock-free SPSC ring (`rtrb`) -> capture worker thread.
//! The callback only converts samples into a pre-allocated scratch buffer, updates the
//! lock-free meter tap, records callback timing and pushes whole frames into the ring.
//! Everything else (pre-roll ring, LTC decode, disk sink, Always-Record, bus monitor) runs
//! on the worker. Ring overflow is counted in [`CaptureHealth`] — never silently dropped.

#[cfg(all(windows, feature = "asio"))]
pub(crate) mod asio;
#[cfg(any(test, all(windows, feature = "asio")))]
mod asio_count;
#[cfg(all(windows, feature = "asio"))]
mod asio_driver;
#[cfg(all(windows, feature = "asio"))]
pub(crate) mod asio_host;
#[cfg(all(windows, feature = "asio"))]
mod asio_link;
#[cfg(any(test, all(windows, feature = "asio")))]
mod asio_pace;
#[cfg(any(test, all(windows, feature = "asio")))]
mod asio_plan;
#[cfg(any(test, all(windows, feature = "asio")))]
mod asio_pump;
#[cfg(any(test, all(windows, feature = "asio")))]
mod asio_ring;
#[cfg(any(test, all(windows, feature = "asio")))]
mod asio_samples;
#[cfg(any(test, all(windows, feature = "asio")))]
mod asio_tear;
#[cfg(any(test, all(windows, feature = "asio")))]
mod asio_watch;
mod capture;
pub(crate) mod comeback;
mod device_gap;
mod devices;
#[cfg(any(test, all(windows, feature = "asio")))]
pub(crate) mod driver_trial;
pub(crate) mod keep_alive;
mod open_gate;
mod out_stream;
pub(crate) mod pro_audio;
pub(crate) mod side_job;

pub use capture::open_capture;
pub use devices::{
    default_output, enumerate_cpal_devices, enumerate_devices, find_device, pick_config,
    AudioDeviceDto, AudioDeviceListDto, Need, OpenDevice, NONE_DEVICE_ID,
};
pub use open_gate::open_timeout;
pub use out_stream::{open_out_stream, Stream};

use crate::audio::live_dsp_bridge::{LiveDspTap, LiveLtcSnapshot, LtcAnchor};
use crate::audio::talkback::{SlateGate, TalkbackInput};
use crate::takes::always_record_bridge::TapeSink;
use crate::takes::drive_writer::TakeFeed;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, StreamTrait};

const DC_BLOCK_R: f32 = 0.995;
/// Seconds of audio the callback->worker ring can absorb if the worker stalls.
const CAPTURE_RING_SECS: usize = 4;
const JITTER_WINDOW: usize = 128;
/// Frames per chunk when handing the pre-roll buffer to the disk writer.
const PREROLL_CHUNK_FRAMES: usize = 4096;

/// One block of interleaved capture audio for Always-Record, tagged with the absolute capture
/// frame of its first sample so the writer can detect gaps and keep BEXT TimeReference exact.
pub struct ArChunk {
    pub abs_frame: u64,
    /// Shared with the take, not copied.
    pub samples: Arc<Vec<f32>>,
}

/// Shared non-blocking sink slot (Always-Record safety tape).
pub type RecordSinkSlot = Arc<Mutex<Option<TapeSink>>>;
pub type BusMonitorSlot = Arc<Mutex<Option<crossbeam_channel::Sender<(Vec<f32>, usize, u32)>>>>;

/// These slots only hold a value that is put in whole, so a fault elsewhere while one was locked
/// leaves nothing half done. Refusing it from then on would cut off headphones and tape for good.
fn open_slot<T>(slot: &Mutex<T>) -> MutexGuard<'_, T> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lock-free per-channel live peak accumulator with 1-pole DC blocker written by the `cpal`
/// audio callback and read+cleared at 60fps by the UI meter emitter.
pub struct LiveMeterTap {
    peaks: Vec<AtomicU32>,
    dc_prev_x: Vec<AtomicU32>,
    dc_prev_y: Vec<AtomicU32>,
    /// Bitmask of hardware channels summed into the RTA feed (bit `ch` = channel `ch`).
    rta_mask: AtomicU64,
    /// Lock-free mono ring of the most recent RTA samples (DC-blocked sum of masked channels).
    rta_ring: Vec<AtomicU32>,
    /// Total RTA samples ever written; `rta_written % RTA_RING_LEN` is the next write slot.
    rta_written: AtomicUsize,
}

/// Mono RTA history kept by the tap (power of two, >= the largest FFT window used).
pub const RTA_RING_LEN: usize = 8192;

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
            rta_mask: AtomicU64::new(0),
            rta_ring: (0..RTA_RING_LEN).map(|_| AtomicU32::new(zero)).collect(),
            rta_written: AtomicUsize::new(0),
        }
    }

    /// Select which hardware channels feed the RTA (bit `ch` set = include channel `ch`).
    pub fn set_rta_mask(&self, mask: u64) {
        self.rta_mask.store(mask, Ordering::Relaxed);
    }

    /// Copy the most recent `out.len()` RTA samples (oldest first) into `out`.
    /// Samples older than the ring (or never written) read as silence.
    pub fn snapshot_rta(&self, out: &mut [f32]) {
        let written = self.rta_written.load(Ordering::Acquire);
        let n = out.len();
        for (i, slot) in out.iter_mut().enumerate() {
            let back = n - i; // 1 = newest sample
            *slot = if back > written || back > RTA_RING_LEN {
                0.0
            } else {
                let idx = (written - back) % RTA_RING_LEN;
                f32::from_bits(self.rta_ring[idx].load(Ordering::Relaxed))
            };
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
        for slot in &self.rta_ring {
            slot.store(zero, Ordering::Relaxed);
        }
        self.rta_written.store(0, Ordering::Release);
    }

    /// Called on the real-time `cpal` callback thread — zero allocations, zero locks.
    pub fn push_interleaved_f32(&self, data: &[f32], channels: usize) {
        if channels == 0 {
            return;
        }
        let limit = channels.min(self.peaks.len());
        let mask = self.rta_mask.load(Ordering::Relaxed);
        let mut written = self.rta_written.load(Ordering::Relaxed);
        for frame in data.chunks_exact(channels) {
            let mut rta_sum = 0.0_f32;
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

                if ch < 64 && mask & (1_u64 << ch) != 0 {
                    rta_sum += y;
                }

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
            self.rta_ring[written % RTA_RING_LEN].store(rta_sum.to_bits(), Ordering::Relaxed);
            written = written.wrapping_add(1);
        }
        self.rta_written.store(written, Ordering::Release);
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

#[derive(Debug, Clone, Default)]
pub struct InputRestarts {
    pub count: u64,
    pub why: String,
    pub last: Option<std::time::Instant>,
}

/// Health counters shared by the callback, the worker, the stream error handler and the UI.
#[derive(Default)]
pub struct CaptureHealth {
    /// Samples lost: thrown away by the system, or because the callback->worker ring was full.
    pub dropped_samples: AtomicU64,
    /// Those of them no silence stands in for: the gap was too long.
    pub left_out: AtomicU64,
    /// Set when the stream reports an error (device unplugged, driver reset ...).
    pub stream_failed: AtomicBool,
    pub stream_error: Mutex<Option<String>>,
    /// The interface runs at this rate although its driver says another one (0 = all is well).
    pub runs_at: AtomicU32,
    /// How often the stream was opened again by itself since the app runs, and the last reason.
    pub restarts: Mutex<InputRestarts>,
    /// The stream is over for certain: open it again at once.
    pub stream_ended: AtomicBool,
    /// Frames delivered by the driver since the stream was opened (0 = not flowing yet).
    pub frames_captured: AtomicU64,
    /// Frames in the most recent driver callback (actual buffer size).
    pub last_buffer_frames: AtomicU32,
    pub timing: CallbackTiming,
    /// Jobs beside the take that had a fault: what the operator misses.
    side_fault: Mutex<Option<String>>,
}

impl CaptureHealth {
    pub fn reset(&self) {
        self.dropped_samples.store(0, Ordering::Relaxed);
        self.left_out.store(0, Ordering::Relaxed);
        self.stream_failed.store(false, Ordering::Relaxed);
        self.stream_ended.store(false, Ordering::Relaxed);
        self.runs_at.store(0, Ordering::Relaxed);
        self.frames_captured.store(0, Ordering::Relaxed);
        self.last_buffer_frames.store(0, Ordering::Relaxed);
        if let Ok(mut g) = self.stream_error.lock() {
            *g = None;
        }
        self.tell_side_fault(None);
        self.timing.reset();
    }

    /// What does not work beside the take, for as long as it lasts. The take itself goes on.
    pub fn side_fault(&self) -> Option<String> {
        open_slot(&self.side_fault).clone()
    }

    pub(crate) fn tell_side_fault(&self, what: Option<String>) {
        *open_slot(&self.side_fault) = what;
    }

    fn clear_stream_error(&self) {
        self.stream_failed.store(false, Ordering::Relaxed);
        if let Ok(mut g) = self.stream_error.lock() {
            *g = None;
        }
    }

    /// The last trouble, for as long as it lasts.
    fn trouble(&self) -> Option<String> {
        self.stream_error.lock().ok().and_then(|g| g.clone())
    }

    fn was_restarted(&self, why: Option<String>) {
        if let Ok(mut g) = self.restarts.lock() {
            g.count += 1;
            g.why = why.unwrap_or_else(|| "it had stopped".to_owned());
            g.last = Some(std::time::Instant::now());
        }
    }

    pub fn restarts(&self) -> InputRestarts {
        self.restarts.lock().map(|g| g.clone()).unwrap_or_default()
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
    /// Frames before the attach that are silence standing in for lost sound.
    pub lost_frames: u64,
    pub sample_rate: u32,
    pub ltc_anchor: Option<LtcAnchor>,
}

enum WorkerCmd {
    AttachRecord {
        feed: TakeFeed,
        preroll_frames: u64,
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
    talkback: Arc<TalkbackInput>,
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
    /// The mixer's own mic: silenced in everything the capture worker hands on for keeping.
    pub talkback: Arc<TalkbackInput>,
    always_rec_sink: RecordSinkSlot,
    bus_monitor_tx: BusMonitorSlot,
    stop_tx: Option<Sender<()>>,
    cmd_tx: Option<Sender<WorkerCmd>>,
}

/// Is it an ASIO driver that runs? Then everyone who uses it is told when it stops.
#[cfg(all(windows, feature = "asio"))]
fn restart_asio(id: &str) -> bool {
    id.starts_with(asio::PREFIX) && asio::start_again()
}
#[cfg(not(all(windows, feature = "asio")))]
fn restart_asio(_: &str) -> bool {
    false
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
            talkback: Arc::default(),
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
        *open_slot(&self.bus_monitor_tx) = tx;
    }

    pub fn set_always_rec_sink(&self, sink: Option<TapeSink>) {
        *open_slot(&self.always_rec_sink) = sink;
    }

    /// Attach the disk writer: the worker first hands over `preroll_frames` of buffered audio,
    /// then forwards every subsequent block — seamless, frame-aligned, no gap or overlap.
    /// Returns `None` if no live stream is running.
    pub fn attach_record(&self, feed: TakeFeed, preroll_frames: u64) -> Option<RecordAttachInfo> {
        let cmd_tx = self.cmd_tx.as_ref()?;
        let (reply, reply_rx) = mpsc::channel();
        cmd_tx
            .send(WorkerCmd::AttachRecord {
                feed,
                preroll_frames,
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
    /// Returns `Ok(None)` for `"none"`, which completes immediately.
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
            talkback: Arc::clone(&self.talkback),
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

    /// Frames the open stream has delivered so far (0 while the driver is still starting).
    pub fn frames_captured(&self) -> u64 {
        self.health.frames_captured.load(Ordering::Relaxed)
    }

    /// Actual driver buffer size in frames, once audio is flowing.
    pub fn buffer_frames(&self) -> Option<u32> {
        let f = self.health.last_buffer_frames.load(Ordering::Relaxed);
        (self.live_active && f > 0).then_some(f)
    }

    pub fn telemetry(&self) -> AudioTelemetry {
        let (peak, p99) = if self.live_active {
            self.health.timing.snapshot()
        } else {
            (0, 0)
        };
        let severity = if !self.live_active {
            "NONE"
        } else if p99 >= 1000 || peak >= 2000 {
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
            ltc: self.live_dsp.ltc_snapshot(),
        }
    }

    /// `input` is open and works, so a change of output need not touch it: pre-roll,
    /// Always-Record and LTC IN go on.
    pub fn has_working_input(&self, input: &str) -> bool {
        self.live_active
            && self.active_input_id == input
            && !self.health.stream_failed.load(Ordering::Relaxed)
    }

    /// Close and open the input again as it is, also in a take: the operator hears that it is
    /// broken. What is returned does it, and may take a moment.
    pub fn restart_input(&self) -> Result<impl FnOnce() + Send + 'static, String> {
        if !self.live_active {
            return Err("No audio interface is open".to_owned());
        }
        let (health, id) = (Arc::clone(&self.health), self.active_input_id.clone());
        Ok(move || {
            if !restart_asio(&id) {
                health.report_stream_error("it was restarted by hand".to_owned());
                health.stream_ended.store(true, Ordering::Release);
            }
        })
    }

    pub fn device_status_tuple(&self) -> (String, String, bool, String) {
        // It may have stopped since it was opened.
        let error = self.live_active.then(|| self.telemetry().stream_error);
        let error = error.flatten();
        (
            self.active_input_id.clone(),
            self.active_output_id.clone(),
            self.live_active && error.is_none(),
            match error {
                Some(e) => format!("NOT RUNNING: {}: {e}", self.active_input_id),
                None => self.status_message.clone(),
            },
        )
    }

    pub fn list_devices(&self) -> AudioDeviceListDto {
        let (a_in, a_out, live, msg) = self.device_status_tuple();
        enumerate_cpal_devices(a_in, a_out, live, msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rta_ring_sums_masked_channels_in_order() {
        let tap = LiveMeterTap::new(4);
        tap.set_rta_mask(0b0101); // channels 0 and 2
                                  // 3 frames x 4 channels; DC blocker passes the first sample of a step unchanged.
        tap.push_interleaved_f32(
            &[0.1, 9.0, 0.2, 9.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            4,
        );
        let mut out = [1.0_f32; 5];
        tap.snapshot_rta(&mut out);
        assert_eq!(out[0], 0.0, "never-written history reads as silence");
        assert_eq!(out[1], 0.0);
        assert!(
            (out[2] - 0.3).abs() < 1e-6,
            "frame 0 = ch0 + ch2, got {}",
            out[2]
        );
        assert!(
            out[3] < 0.0 && out[4] < 0.0,
            "DC blocker decays after the step"
        );
        tap.reset();
        tap.snapshot_rta(&mut out);
        assert!(out.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn an_input_that_stopped_is_not_called_live() {
        let mut a = LiveAudioSession::new(2);
        (a.live_active, a.active_input_id) = (true, "Line".into());
        a.status_message = "LIVE: Line".into();
        assert_eq!(a.device_status_tuple().3, "LIVE: Line");
        a.health.report_stream_error("unplugged".into());
        let (_, _, live, text) = a.device_status_tuple();
        assert_eq!(
            (live, text.as_str()),
            (false, "NOT RUNNING: Line: unplugged")
        );
        a.health.clear_stream_error();
        assert!(a.device_status_tuple().2, "it came back");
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
}
