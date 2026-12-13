//! Lock-free `rtrb` pre-roll & capture SPSC ring buffer (`docs/AUDIO_PIPELINE.md` §2–3).
//!
//! Pre-allocates the entire buffer once at startup (`sample_rate * pre_roll_secs * channels * 2`).
//! The RT producer never allocates, never blocks, and tracks dropped frames atomically.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Serialize};

use crate::backend::is_supported_sample_rate;
use crate::bitset::MAX_TRACKS;
use crate::error::{CoreError, Result};

/// Minimum allowed pre-roll duration in seconds (`3s`).
pub const MIN_PRE_ROLL_SECS: u32 = 3;
/// Default broadcast pre-roll duration in seconds (`5s`, Q9 / `DESIGN_PHILOSOPHY.md` §4).
pub const DEFAULT_PRE_ROLL_SECS: u32 = 5;
/// Maximum allowed pre-roll duration in seconds (`10s`).
pub const MAX_PRE_ROLL_SECS: u32 = 10;

/// Configuration for the lock-free capture + pre-roll ring buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreRollConfig {
    pub channels: usize,
    pub sample_rate: u32,
    pub pre_roll_secs: u32,
    /// Safety capacity multiplier (default `2`, matching `AUDIO_PIPELINE.md` §2).
    pub safety_factor: usize,
}

impl PreRollConfig {
    /// Default 64-channel 48 kHz 5-second pre-roll configuration.
    pub fn new(channels: usize, sample_rate: u32, pre_roll_secs: u32) -> Result<Self> {
        if channels == 0 || channels > MAX_TRACKS {
            return Err(CoreError::InvalidChannelCount {
                channels,
                max: MAX_TRACKS,
            });
        }
        if !is_supported_sample_rate(sample_rate) {
            return Err(CoreError::UnsupportedSampleRate(sample_rate));
        }
        if pre_roll_secs > MAX_PRE_ROLL_SECS {
            return Err(CoreError::InvalidRingConfig(format!(
                "pre_roll_secs {pre_roll_secs} exceeds max {MAX_PRE_ROLL_SECS}"
            )));
        }
        Ok(Self {
            channels,
            sample_rate,
            pre_roll_secs,
            safety_factor: 2,
        })
    }

    /// Number of audio frames covered by the pre-roll window.
    #[inline]
    pub fn pre_roll_frames(&self) -> usize {
        (self.sample_rate as usize) * (self.pre_roll_secs as usize)
    }

    /// Total `f32` sample capacity allocated in the underlying `rtrb` ring.
    #[inline]
    pub fn capacity_samples(&self) -> usize {
        let base_frames = self.pre_roll_frames().max(self.sample_rate as usize); // Always at least 1s backing even when pre_roll=0
        base_frames * self.channels * self.safety_factor.max(1)
    }

    /// Exact RAM footprint in bytes (`f32` = 4 bytes) per `AUDIO_PIPELINE.md` §2.
    #[inline]
    pub fn ram_budget_bytes(&self) -> u64 {
        (self.capacity_samples() as u64) * (std::mem::size_of::<f32>() as u64)
    }
}

/// Shared lock-free telemetry counters for a ring buffer pair.
#[derive(Debug, Default)]
pub struct RingStats {
    frames_pushed: AtomicU64,
    frames_dropped: AtomicU64,
    frames_popped: AtomicU64,
    overrun_events: AtomicU64,
}

impl RingStats {
    #[inline]
    pub fn frames_pushed(&self) -> u64 {
        self.frames_pushed.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn frames_dropped(&self) -> u64 {
        self.frames_dropped.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn frames_popped(&self) -> u64 {
        self.frames_popped.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn overrun_events(&self) -> u64 {
        self.overrun_events.load(Ordering::Relaxed)
    }
}

/// RT-safe producer half of the capture ring buffer.
pub struct AudioRingProducer {
    producer: Producer<f32>,
    channels: usize,
    stats: Arc<RingStats>,
}

impl AudioRingProducer {
    /// Push interleaved frames without blocking or allocating.
    ///
    /// Returns the number of complete frames pushed. Any excess frames when full
    /// are accounted in `RingStats::frames_dropped()`.
    #[inline]
    pub fn push_interleaved(&mut self, samples: &[f32]) -> usize {
        if self.channels == 0 {
            return 0;
        }
        let total_frames = samples.len() / self.channels;
        if total_frames == 0 {
            return 0;
        }
        let avail_frames = self.producer.slots() / self.channels;
        let to_write_frames = total_frames.min(avail_frames);
        let to_write_samples = to_write_frames * self.channels;

        if to_write_samples > 0 {
            if let Ok(mut chunk) = self.producer.write_chunk_uninit(to_write_samples) {
                let (first, second) = chunk.as_mut_slices();
                let split = first.len();
                for (dst, &src) in first.iter_mut().zip(samples[..split].iter()) {
                    dst.write(src);
                }
                for (dst, &src) in second
                    .iter_mut()
                    .zip(samples[split..to_write_samples].iter())
                {
                    dst.write(src);
                }
                // SAFETY: Every slot in `first` and `second` (total `to_write_samples`) was initialized above.
                unsafe {
                    chunk.commit_all();
                }
                self.stats
                    .frames_pushed
                    .fetch_add(to_write_frames as u64, Ordering::Relaxed);
            }
        }

        let dropped = total_frames - to_write_frames;
        if dropped > 0 {
            self.stats
                .frames_dropped
                .fetch_add(dropped as u64, Ordering::Relaxed);
            self.stats.overrun_events.fetch_add(1, Ordering::Relaxed);
        }
        to_write_frames
    }

    /// Available free frames currently writable without overrun.
    #[inline]
    pub fn free_frames(&self) -> usize {
        self.producer.slots() / self.channels.max(1)
    }

    /// Shared lock-free ring statistics.
    pub fn stats(&self) -> Arc<RingStats> {
        Arc::clone(&self.stats)
    }
}

/// Non-RT consumer half of the capture ring buffer with rolling pre-roll history.
pub struct AudioRingConsumer {
    consumer: Consumer<f32>,
    channels: usize,
    pre_roll_max_frames: usize,
    /// Circular rolling pre-roll history buffer (`pre_roll_max_frames * channels`).
    history: Vec<f32>,
    history_write_frame: usize,
    history_filled_frames: usize,
    stats: Arc<RingStats>,
}

impl AudioRingConsumer {
    /// Pop up to `dst.len() / channels` interleaved frames into `dst`.
    /// Returns the number of frames popped.
    pub fn pop_interleaved(&mut self, dst: &mut [f32]) -> usize {
        let ch = self.channels;
        if ch == 0 {
            return 0;
        }
        let max_frames = dst.len() / ch;
        let avail_frames = self.consumer.slots() / ch;
        let n_frames = max_frames.min(avail_frames);
        let n_samples = n_frames * ch;
        if n_samples == 0 {
            return 0;
        }

        if let Ok(chunk) = self.consumer.read_chunk(n_samples) {
            let (first, second) = chunk.as_slices();
            let split = first.len();
            dst[..split].copy_from_slice(first);
            dst[split..n_samples].copy_from_slice(second);
            chunk.commit_all();
            self.stats
                .frames_popped
                .fetch_add(n_frames as u64, Ordering::Relaxed);
            return n_frames;
        }
        0
    }

    /// Drain incoming audio while IDLE and keep the rolling pre-roll window updated.
    /// Returns the number of frames absorbed into the rolling pre-roll history.
    pub fn pump_idle_pre_roll(&mut self, scratch: &mut [f32]) -> usize {
        let mut total = 0usize;
        loop {
            let popped = self.pop_interleaved(scratch);
            if popped == 0 {
                break;
            }
            self.push_history_frames(&scratch[..popped * self.channels], popped);
            total += popped;
        }
        total
    }

    /// Extract the chronologically ordered pre-roll frames (up to `pre_roll_max_frames`)
    /// into `out` and clear the rolling history so it is stamped once on `REC` start.
    /// Returns the number of pre-roll frames extracted (the WAV `cue ` marker offset!).
    pub fn take_pre_roll_into(&mut self, out: &mut Vec<f32>) -> usize {
        out.clear();
        let filled = self.history_filled_frames;
        if filled == 0 || self.pre_roll_max_frames == 0 {
            return 0;
        }
        let ch = self.channels;
        out.reserve(filled * ch);
        let cap = self.pre_roll_max_frames;
        let start_frame = if filled < cap {
            0
        } else {
            self.history_write_frame
        };
        let first_part = (cap - start_frame).min(filled);
        let second_part = filled - first_part;

        out.extend_from_slice(&self.history[start_frame * ch..(start_frame + first_part) * ch]);
        if second_part > 0 {
            out.extend_from_slice(&self.history[..second_part * ch]);
        }

        self.history_write_frame = 0;
        self.history_filled_frames = 0;
        filled
    }

    /// Number of frames currently buffered in the rolling pre-roll window.
    #[inline]
    pub fn pre_roll_buffered_frames(&self) -> usize {
        self.history_filled_frames
    }

    /// Frames currently waiting in the lock-free `rtrb` queue.
    #[inline]
    pub fn available_frames(&self) -> usize {
        self.consumer.slots() / self.channels.max(1)
    }

    /// Shared lock-free ring statistics.
    pub fn stats(&self) -> Arc<RingStats> {
        Arc::clone(&self.stats)
    }

    fn push_history_frames(&mut self, samples: &[f32], frames: usize) {
        let cap = self.pre_roll_max_frames;
        if cap == 0 || frames == 0 {
            return;
        }
        let ch = self.channels;
        let (src, count) = if frames >= cap {
            (&samples[(frames - cap) * ch..frames * ch], cap)
        } else {
            (&samples[..frames * ch], frames)
        };

        let first = (cap - self.history_write_frame).min(count);
        let dst_off = self.history_write_frame * ch;
        self.history[dst_off..dst_off + first * ch].copy_from_slice(&src[..first * ch]);

        let rem = count - first;
        if rem > 0 {
            self.history[..rem * ch].copy_from_slice(&src[first * ch..count * ch]);
        }

        self.history_write_frame = (self.history_write_frame + count) % cap;
        self.history_filled_frames = (self.history_filled_frames + count).min(cap);
    }
}

/// Construct a pre-allocated, pre-faulted lock-free `(AudioRingProducer, AudioRingConsumer)` pair.
pub fn create_audio_ring(config: PreRollConfig) -> Result<(AudioRingProducer, AudioRingConsumer)> {
    let cap_samples = config.capacity_samples();
    let (mut producer, mut consumer) = RingBuffer::<f32>::new(cap_samples);
    // Pre-fault every virtual page in the `rtrb` ring buffer at startup so the RT audio
    // callback NEVER incurs OS demand-paging page faults during live recording (`AUDIO_PIPELINE.md` §3).
    if let Ok(mut chunk) = producer.write_chunk_uninit(cap_samples) {
        let (first, second) = chunk.as_mut_slices();
        for slot in first.iter_mut() {
            slot.write(0.0);
        }
        for slot in second.iter_mut() {
            slot.write(0.0);
        }
        // SAFETY: Every slot across `first` and `second` was initialized to `0.0` above.
        unsafe {
            chunk.commit_all();
        }
    }
    if let Ok(chunk) = consumer.read_chunk(cap_samples) {
        chunk.commit_all();
    }

    let stats = Arc::new(RingStats::default());
    let pre_roll_frames = config.pre_roll_frames();
    let mut history = vec![0.0_f32; pre_roll_frames * config.channels];
    // Touch every 4 KiB page of the rolling history buffer up front as well.
    for page_idx in (0..history.len()).step_by(1024) {
        history[page_idx] = 0.0;
    }

    Ok((
        AudioRingProducer {
            producer,
            channels: config.channels,
            stats: Arc::clone(&stats),
        },
        AudioRingConsumer {
            consumer,
            channels: config.channels,
            pre_roll_max_frames: pre_roll_frames,
            history,
            history_write_frame: 0,
            history_filled_frames: 0,
            stats,
        },
    ))
}
