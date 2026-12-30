//! Live OS audio interface enumeration & real-time-safe capture via `cpal`
//! (Windows WASAPI / ASIO / Linux ALSA).
//!
//! Pipeline: `cpal` callback -> lock-free SPSC ring (`rtrb`) -> capture worker thread.
//! The callback only converts samples into a pre-allocated scratch buffer, updates the
//! lock-free meter tap, records callback timing and pushes whole frames into the ring.
//! Everything else (pre-roll ring, LTC decode, disk sink, Always-Record, bus monitor) runs
//! on the worker. Ring overflow is counted in [`CaptureHealth`] — never silently dropped.

mod health;
pub use health::{CaptureHealth, InputRestarts};

mod meter_tap;
pub use meter_tap::LiveMeterTap;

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

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cpal::traits::{DeviceTrait, StreamTrait};

/// Seconds of audio the callback->worker ring can absorb if the worker stalls: more if that
/// takes no more than this many samples (96 MB).
const CAPTURE_RING_SECS: std::ops::RangeInclusive<usize> = 4..=20;
const CAPTURE_RING_SAMPLES: usize = 24_000_000;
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
/// Live sound for headphones and outputs, with its channels and sample rate.
pub type LiveSound = (Arc<Vec<f32>>, usize, u32);
pub type BusMonitorSlot = Arc<Mutex<Option<crossbeam_channel::Sender<LiveSound>>>>;

/// These slots only hold a value that is put in whole, so a fault elsewhere while one was locked
/// leaves nothing half done. Refusing it from then on would cut off headphones and tape for good.
pub(crate) fn open_slot<T>(slot: &Mutex<T>) -> MutexGuard<'_, T> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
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

    pub fn set_bus_monitor_tx(&self, tx: Option<crossbeam_channel::Sender<LiveSound>>) {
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
        enumerate_cpal_devices(self.device_status_tuple(), false)
    }
}

#[cfg(test)]
#[path = "audio_io_tests.rs"]
mod tests;
