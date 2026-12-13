//! Always-on zero-admin RT Callback Jitter / DPC Latency Monitor (`docs/RELIABILITY_AND_DPC.md` §2.1).
//!
//! Uses a lock-free `rtrb` SPSC ring buffer (65,536 samples) inside the RT audio callback so
//! timing capture performs zero heap allocations and zero locks.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Serialize};

/// Default SPSC jitter ring capacity (`65,536` samples, `RELIABILITY_AND_DPC.md` §2.1).
pub const JITTER_RING_CAPACITY: usize = 65_536;

/// Single callback timing observation pushed from the RT thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct JitterSample {
    /// Timestamp in microseconds since monitor creation.
    pub timestamp_us: u64,
    /// Actual inter-callback delta in microseconds.
    pub actual_delta_us: u64,
    /// Expected nominal buffer period in microseconds.
    pub expected_delta_us: u64,
    /// Absolute timing jitter `|actual - expected|` in microseconds.
    pub jitter_us: u64,
}

/// Configurable DPC/Jitter severity thresholds (`RELIABILITY_AND_DPC.md` §2.1 & §5.4).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct JitterThresholds {
    /// Yellow warning if rolling p99 >= this value (default `1_000` µs = 1.0 ms).
    pub warn_p99_us: u64,
    /// Yellow warning if any single spike >= this value (default `1_500` µs = 1.5 ms).
    pub warn_spike_us: u64,
    /// Yellow warning if spike exceeds this fraction of nominal buffer period (default `0.40`).
    pub warn_period_fraction: f64,
    /// Red critical if rolling p99 >= this value (default `5_000` µs = 5.0 ms).
    pub critical_p99_us: u64,
    /// Red critical if any single spike >= this value (default `10_000` µs = 10.0 ms).
    pub critical_spike_us: u64,
}

impl Default for JitterThresholds {
    fn default() -> Self {
        Self {
            warn_p99_us: 1_000,
            warn_spike_us: 1_500,
            warn_period_fraction: 0.40,
            critical_p99_us: 5_000,
            critical_spike_us: 10_000,
        }
    }
}

/// UI DPC badge state (`RELIABILITY_AND_DPC.md` §2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DpcSeverity {
    #[default]
    Green,
    Warning,
    Critical,
}

/// Computed 10Hz telemetry snapshot exported to the UI and Sound Report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JitterSummary {
    pub sample_count: u64,
    pub expected_period_us: u64,
    pub peak_10s_us: u64,
    pub p99_60s_us: u64,
    pub p99_9_60s_us: u64,
    pub over_1ms_count: u64,
    pub over_5ms_count: u64,
    pub over_10ms_count: u64,
    pub severity: DpcSeverity,
    pub recommended_asio_buffer: Option<usize>,
}

/// RT-safe producer side invoked on every audio callback (zero allocations, zero locks).
pub struct JitterProbe {
    producer: Producer<JitterSample>,
    expected_delta_us: u64,
    origin: Instant,
    last_ts_us: Option<u64>,
    last_callback_epoch_us: Arc<AtomicU64>,
    dropped_samples: Arc<AtomicU64>,
}

impl JitterProbe {
    /// Record an audio callback firing using monotonic clock timing (QPC on Windows).
    #[inline]
    pub fn on_callback_now(&mut self) -> Option<JitterSample> {
        let now_us = self.origin.elapsed().as_micros() as u64;
        self.on_callback_at_us(now_us)
    }

    /// Record an audio callback at an explicit monotonic microsecond timestamp (deterministic tests).
    #[inline]
    pub fn on_callback_at_us(&mut self, timestamp_us: u64) -> Option<JitterSample> {
        self.last_callback_epoch_us
            .store(timestamp_us, Ordering::Relaxed);
        let prev = match self.last_ts_us {
            Some(p) => p,
            None => {
                self.last_ts_us = Some(timestamp_us);
                return None;
            }
        };
        self.last_ts_us = Some(timestamp_us);
        let actual_delta_us = timestamp_us.saturating_sub(prev);
        let jitter_us = actual_delta_us.abs_diff(self.expected_delta_us);
        let sample = JitterSample {
            timestamp_us,
            actual_delta_us,
            expected_delta_us: self.expected_delta_us,
            jitter_us,
        };
        if self.producer.push(sample).is_err() {
            self.dropped_samples.fetch_add(1, Ordering::Relaxed);
        }
        Some(sample)
    }

    /// Reset baseline after stream stop/restart so pause gap is not counted as jitter.
    #[inline]
    pub fn reset_baseline(&mut self) {
        self.last_ts_us = None;
    }

    /// Shared atomic timestamp (`µs` since monitor start) of the most recent callback for watchdog checks.
    pub fn last_callback_us_atomic(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.last_callback_epoch_us)
    }
}

/// Non-RT telemetry consumer draining [`JitterProbe`] every ~100 ms.
pub struct JitterAnalyzer {
    consumer: Consumer<JitterSample>,
    expected_delta_us: u64,
    thresholds: JitterThresholds,
    window_60s: VecDeque<JitterSample>,
    scratch_sorted: Vec<u64>,
    total_samples: u64,
    over_1ms: u64,
    over_5ms: u64,
    over_10ms: u64,
    max_single_us: u64,
    dropped_samples: Arc<AtomicU64>,
}

impl JitterAnalyzer {
    /// Drain all pending samples from the lock-free ring and update rolling windows.
    /// Returns the number of newly drained samples.
    pub fn drain(&mut self) -> usize {
        let mut count = 0usize;
        let mut latest_ts = self.window_60s.back().map(|s| s.timestamp_us).unwrap_or(0);

        while let Ok(sample) = self.consumer.pop() {
            count += 1;
            self.total_samples += 1;
            latest_ts = latest_ts.max(sample.timestamp_us);
            if sample.jitter_us > 1_000 {
                self.over_1ms += 1;
            }
            if sample.jitter_us > 5_000 {
                self.over_5ms += 1;
            }
            if sample.jitter_us > 10_000 {
                self.over_10ms += 1;
            }
            self.max_single_us = self.max_single_us.max(sample.jitter_us);
            self.window_60s.push_back(sample);
        }

        // Trim samples older than 60 seconds
        let cutoff_60s = latest_ts.saturating_sub(60_000_000);
        while let Some(front) = self.window_60s.front() {
            if front.timestamp_us < cutoff_60s {
                self.window_60s.pop_front();
            } else {
                break;
            }
        }
        count
    }

    /// Compute current rolling peak (10s), p99 (60s), p99.9 (60s), badge severity, and ASIO advice.
    pub fn summary(&mut self) -> JitterSummary {
        let latest_ts = self.window_60s.back().map(|s| s.timestamp_us).unwrap_or(0);
        let cutoff_10s = latest_ts.saturating_sub(10_000_000);

        let mut peak_10s = 0u64;
        self.scratch_sorted.clear();
        for s in &self.window_60s {
            if s.timestamp_us >= cutoff_10s {
                peak_10s = peak_10s.max(s.jitter_us);
            }
            self.scratch_sorted.push(s.jitter_us);
        }
        self.scratch_sorted.sort_unstable();

        let p99 = percentile_sorted(&self.scratch_sorted, 0.99);
        let p99_9 = percentile_sorted(&self.scratch_sorted, 0.999);

        let period_warn_us =
            ((self.expected_delta_us as f64) * self.thresholds.warn_period_fraction).round() as u64;
        let spike_warn_thresh = self.thresholds.warn_spike_us.min(period_warn_us.max(250));

        let severity = if peak_10s >= self.thresholds.critical_spike_us
            || p99 >= self.thresholds.critical_p99_us
        {
            DpcSeverity::Critical
        } else if peak_10s >= spike_warn_thresh || p99 >= self.thresholds.warn_p99_us {
            DpcSeverity::Warning
        } else {
            DpcSeverity::Green
        };

        let recommended_asio_buffer = if p99 > 3_000 {
            Some(1024)
        } else if p99 > 1_000 {
            Some(512)
        } else {
            None
        };

        JitterSummary {
            sample_count: self.total_samples,
            expected_period_us: self.expected_delta_us,
            peak_10s_us: peak_10s,
            p99_60s_us: p99,
            p99_9_60s_us: p99_9,
            over_1ms_count: self.over_1ms,
            over_5ms_count: self.over_5ms,
            over_10ms_count: self.over_10ms,
            severity,
            recommended_asio_buffer,
        }
    }

    /// Number of telemetry samples dropped due to ring saturation.
    pub fn dropped_telemetry_samples(&self) -> u64 {
        self.dropped_samples.load(Ordering::Relaxed)
    }

    /// Highest single jitter spike seen since monitor start.
    pub fn all_time_peak_us(&self) -> u64 {
        self.max_single_us
    }
}

/// Create a paired lock-free `(JitterProbe, JitterAnalyzer)` for `buffer_frames @ sample_rate`.
pub fn create_jitter_monitor(
    buffer_frames: usize,
    sample_rate: u32,
    thresholds: JitterThresholds,
) -> (JitterProbe, JitterAnalyzer) {
    let expected_delta_us = (((buffer_frames.max(1) as f64) / (sample_rate.max(1) as f64))
        * 1_000_000.0)
        .round() as u64;
    let (producer, consumer) = RingBuffer::<JitterSample>::new(JITTER_RING_CAPACITY);
    let dropped = Arc::new(AtomicU64::new(0));
    let last_cb = Arc::new(AtomicU64::new(0));

    let probe = JitterProbe {
        producer,
        expected_delta_us,
        origin: Instant::now(),
        last_ts_us: None,
        last_callback_epoch_us: last_cb,
        dropped_samples: Arc::clone(&dropped),
    };
    let analyzer = JitterAnalyzer {
        consumer,
        expected_delta_us,
        thresholds,
        window_60s: VecDeque::with_capacity(4096),
        scratch_sorted: Vec::with_capacity(4096),
        total_samples: 0,
        over_1ms: 0,
        over_5ms: 0,
        over_10ms: 0,
        max_single_us: 0,
        dropped_samples: dropped,
    };
    (probe, analyzer)
}

fn percentile_sorted(sorted: &[u64], q: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = (((sorted.len() - 1) as f64) * q.clamp(0.0, 1.0)).ceil() as usize;
    sorted[idx.min(sorted.len() - 1)]
}
