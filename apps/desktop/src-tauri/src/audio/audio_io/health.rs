//! How the input is doing: callback timing, lost sound, restarts.

use super::open_slot;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

pub(super) const JITTER_WINDOW: usize = 128;

/// Lock-free measurement of real OS audio callback inter-arrival jitter (DPC proxy).
pub struct CallbackTiming {
    origin: Instant,
    last_ns: AtomicU64,
    window: Vec<AtomicU32>,
    idx: AtomicUsize,
    peak_us: AtomicU32,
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

    pub(super) fn clear_stream_error(&self) {
        self.stream_failed.store(false, Ordering::Relaxed);
        if let Ok(mut g) = self.stream_error.lock() {
            *g = None;
        }
    }

    /// The last trouble, for as long as it lasts.
    pub(super) fn trouble(&self) -> Option<String> {
        self.stream_error.lock().ok().and_then(|g| g.clone())
    }

    pub(super) fn was_restarted(&self, why: Option<String>) {
        if let Ok(mut g) = self.restarts.lock() {
            g.count += 1;
            g.why = why.unwrap_or_else(|| "it had stopped".to_owned());
            g.last = Some(std::time::Instant::now());
        }
    }

    pub fn restarts(&self) -> InputRestarts {
        self.restarts.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub(super) fn report_stream_error(&self, msg: String) {
        self.stream_failed.store(true, Ordering::Relaxed);
        if let Ok(mut g) = self.stream_error.lock() {
            *g = Some(msg);
        }
    }
}
