//! Peaks per input and the sound for the spectrum, written by the driver callback.

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

pub(super) const DC_BLOCK_R: f32 = 0.995;

/// Mono RTA history kept by the tap (power of two, >= the largest FFT window used).
pub const RTA_RING_LEN: usize = 8192;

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
