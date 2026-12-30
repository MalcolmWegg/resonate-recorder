//! The driver callback: into the ring, never waiting, never allocating.

use super::super::device_gap::DeviceGap;
use super::super::*;

/// Audio went missing after `at` samples: the worker puts `samples` of silence there, so what
/// follows still matches its timecode.
#[derive(Clone, Copy)]
pub(in crate::audio::audio_io) struct Hole {
    pub(super) at: u64,
    pub(super) samples: u64,
}

/// Real-time capture state owned by the `cpal` callback closure.
pub(in crate::audio::audio_io) struct RtCapture {
    pub(super) producer: rtrb::Producer<f32>,
    pub(super) holes: rtrb::Producer<Hole>,
    /// Samples pushed to `producer` so far.
    pub(super) pushed: u64,
    /// Lost samples not yet handed to `holes`.
    pub(super) missing: u64,
    pub(super) scratch: Vec<f32>,
    pub(super) tap: Arc<LiveMeterTap>,
    pub(super) health: Arc<CaptureHealth>,
    /// The device opened in time. Before that its sound and errors touch nothing: another
    /// device may be in use.
    pub(in crate::audio::audio_io) in_use: Arc<AtomicBool>,
    pub(super) channels: usize,
    pub(super) sample_rate: u32,
    pub(super) gap: DeviceGap,
    pub(super) started: std::time::Instant,
    /// WASAPI stamps every packet with the computer's clock.
    pub(super) wasapi: bool,
    pub(super) first_packet: Option<cpal::StreamInstant>,
    /// When the last packet came, by the clock of the stream.
    pub(super) last_packet: Option<cpal::StreamInstant>,
}

pub(in crate::audio::audio_io) fn conv_f32(s: f32) -> f32 {
    s
}

pub(in crate::audio::audio_io) fn conv_i16(s: i16) -> f32 {
    f32::from(s) / 32_768.0
}

pub(in crate::audio::audio_io) fn conv_u16(s: u16) -> f32 {
    (f32::from(s) - 32_768.0) / 32_768.0
}

pub(in crate::audio::audio_io) fn conv_i32(s: i32) -> f32 {
    (f64::from(s) / 2_147_483_648.0) as f32
}

pub(in crate::audio::audio_io) fn conv_u32(s: u32) -> f32 {
    ((f64::from(s) - 2_147_483_648.0) / 2_147_483_648.0) as f32
}

pub(in crate::audio::audio_io) fn conv_f64(s: f64) -> f32 {
    s as f32
}

impl RtCapture {
    pub(in crate::audio::audio_io) fn new(
        (producer, holes): (rtrb::Producer<f32>, rtrb::Producer<Hole>),
        (channels, sample_rate): (usize, u32),
        tap: &Arc<LiveMeterTap>,
        health: &Arc<CaptureHealth>,
        asio: bool,
    ) -> Self {
        Self {
            producer,
            holes,
            pushed: 0,
            missing: 0,
            scratch: vec![0.0; channels * 16_384],
            tap: Arc::clone(tap),
            health: Arc::clone(health),
            in_use: Arc::default(),
            channels,
            sample_rate,
            gap: if asio {
                DeviceGap::for_asio()
            } else {
                DeviceGap::default()
            },
            started: std::time::Instant::now(),
            wasapi: cfg!(windows) && !asio,
            first_packet: None,
            last_packet: None,
        }
    }

    fn lose(&mut self, samples: u64) {
        self.health
            .dropped_samples
            .fetch_add(samples, Ordering::Relaxed);
        self.missing += samples;
    }

    /// Sound from an ASIO driver's own process.
    #[cfg(any(test, all(windows, feature = "asio")))]
    pub(in crate::audio::audio_io) fn driver_block(
        &mut self,
        b: &super::super::asio_pump::Block<'_>,
    ) {
        let frames = b.samples.len() / self.channels.max(1);
        self.health.runs_at.store(b.runs_at, Ordering::Relaxed);
        if b.skipped > 0 {
            self.lose(b.skipped * self.channels.max(1) as u64);
            self.gap.skipped(b.skipped, self.sample_rate);
        }
        let len = frames as f64 / f64::from(self.sample_rate.max(1));
        let at = self.started.elapsed().as_secs_f64() - b.age.as_secs_f64() - len;
        self.place(at, frames);
        self.process(b.samples, conv_f32);
    }

    /// The same stream goes on after a pause.
    pub(in crate::audio::audio_io) fn resumed(&mut self) {
        self.gap.resumed();
    }

    /// Notice audio that was lost before it reached us.
    pub(in crate::audio::audio_io) fn check_gap(
        &mut self,
        samples: usize,
        ts: cpal::InputStreamTimestamp,
    ) {
        let ch = self.channels.max(1);
        let at = if self.wasapi {
            let first = self.first_packet.get_or_insert(ts.capture);
            let at = ts.capture.duration_since(first).unwrap_or_default();
            at.as_secs_f64()
        } else {
            // Elsewhere stamps start over when the input was started again: what is missing is
            // missing right here. A packet holds everything up to now, unless the sound system
            // says its audio is older still.
            let last = self.last_packet.replace(ts.callback);
            if last.is_some_and(|last| {
                last.duration_since(&ts.callback)
                    .is_some_and(|d| !d.is_zero())
            }) {
                self.gap.resumed();
            }
            let age = ts.callback.duration_since(&ts.capture).unwrap_or_default();
            let len = (samples / ch) as f64 / f64::from(self.sample_rate.max(1));
            self.started.elapsed().as_secs_f64() - age.as_secs_f64().max(len)
        };
        self.place(at, samples / ch);
    }

    /// The first of these frames was captured at `at` seconds.
    pub(super) fn place(&mut self, at: f64, frames: usize) {
        let lost = self.gap.packet(at, frames, self.sample_rate);
        if lost > 0 {
            self.lose(lost * self.channels.max(1) as u64);
        }
    }

    #[inline]
    pub(in crate::audio::audio_io) fn process<T: Copy>(&mut self, data: &[T], conv: fn(T) -> f32) {
        let ch = self.channels.max(1);
        let frames = data.len() / ch;
        self.health.timing.on_callback(frames, self.sample_rate);
        self.health
            .frames_captured
            .fetch_add(frames as u64, Ordering::Relaxed);
        self.health
            .last_buffer_frames
            .store(frames as u32, Ordering::Relaxed);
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
        if fit > 0 {
            // Announce the hole before the audio that follows it.
            let hole = Hole {
                at: self.pushed,
                samples: self.missing,
            };
            if hole.samples > 0 && self.holes.push(hole).is_ok() {
                self.missing = 0;
            }
            if self.producer.push_entire_slice(&buf[..fit]).is_ok() {
                self.pushed += fit as u64;
            }
        }
        if fit < n {
            self.lose((n - fit) as u64);
        }
    }
}
