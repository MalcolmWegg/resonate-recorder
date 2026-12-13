//! Safe Wedged-Driver Detection & Sub-Second Auto-Reset with Anti-Loop Circuit Breaker
//! (`docs/RELIABILITY_AND_DPC.md` §6).
//!
//! Strict Hard-Wedge Triggers ONLY (zero false positives on clean takes or silent mics):
//! 1. Official ASIO `kAsioResetRequest` / `kAsioResyncRequest`.
//! 2. Hard RT callback stall (`> 250 ms` with zero callbacks).
//! 3. Stuck NON-ZERO DMA buffer (`>= 4` consecutive bit-identical non-zero callbacks).
//!
//! Anti-Loop Circuit Breaker: max **2 auto-resets within 30 seconds**, then falls back to a
//! 2-second reconnect probe with `AudioInterfaceLost`.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

/// Hard callback stall threshold in milliseconds (`250 ms`).
pub const HARD_STALL_MS: u64 = 250;
/// Consecutive identical non-zero DMA buffers required to classify a wedged DMA ring (`4`).
pub const STUCK_DMA_CONSECUTIVE_BLOCKS: u32 = 4;
/// Anti-loop circuit breaker limit (`2` auto-resets per `30_000 ms`).
pub const CIRCUIT_BREAKER_MAX_RESETS: usize = 2;
pub const CIRCUIT_BREAKER_WINDOW_MS: u64 = 30_000;
/// Reconnect probe interval once circuit breaker trips (`2_000 ms`).
pub const RECONNECT_PROBE_INTERVAL_MS: u64 = 2_000;

/// Strict reason for triggering an atomic driver reset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WedgeTrigger {
    AsioResetRequest,
    AsioResyncRequest,
    HardCallbackStall { stall_ms: u64 },
    StuckNonZeroDma { consecutive_blocks: u32 },
    ManualOverride,
}

/// Decision returned by [`WedgeDetector`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WedgeAction {
    Healthy,
    /// Finalize current BWF (`fsync`), reset driver, resume seamlessly into `_PART2.WAV`.
    AutoResetAndResumePart(WedgeTrigger),
    /// Circuit breaker tripped (>= 2 auto-resets in 30s): preserve files and probe every 2s.
    CircuitBreakerTripped {
        probe_interval_ms: u64,
    },
}

/// Zero-allocation wedged-driver detector with 2-in-30s anti-loop circuit breaker.
#[derive(Debug)]
pub struct WedgeDetector {
    last_payload_hash: Option<u64>,
    identical_nonzero_streak: u32,
    auto_reset_timestamps_ms: VecDeque<u64>,
    circuit_open: bool,
}

impl Default for WedgeDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl WedgeDetector {
    pub fn new() -> Self {
        Self {
            last_payload_hash: None,
            identical_nonzero_streak: 0,
            auto_reset_timestamps_ms: VecDeque::with_capacity(8),
            circuit_open: false,
        }
    }

    /// Inspect an incoming RT audio buffer for a stuck **non-zero** DMA loop (zero allocations).
    ///
    /// Strictly ignores all-zero / digital-silence buffers so muted/quiet mics NEVER false-trigger.
    pub fn observe_audio_block(&mut self, samples: &[f32], now_ms: u64) -> WedgeAction {
        let mut any_nonzero = false;
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for &s in samples {
            let bits = s.to_bits();
            // Treat both +0.0 and -0.0 as digital silence
            if (bits & 0x7FFF_FFFF) != 0 {
                any_nonzero = true;
            }
            hash ^= bits as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }

        if !any_nonzero {
            // Digital silence is NEVER a stuck DMA wedge!
            self.last_payload_hash = None;
            self.identical_nonzero_streak = 0;
            return WedgeAction::Healthy;
        }

        if self.last_payload_hash == Some(hash) {
            self.identical_nonzero_streak = self.identical_nonzero_streak.saturating_add(1);
        } else {
            self.last_payload_hash = Some(hash);
            self.identical_nonzero_streak = 1;
        }

        if self.identical_nonzero_streak >= STUCK_DMA_CONSECUTIVE_BLOCKS {
            let streak = self.identical_nonzero_streak;
            self.identical_nonzero_streak = 0;
            self.last_payload_hash = None;
            return self.request_auto_reset(
                WedgeTrigger::StuckNonZeroDma {
                    consecutive_blocks: streak,
                },
                now_ms,
            );
        }
        WedgeAction::Healthy
    }

    /// Check elapsed time since last RT callback (`> 250 ms` = hard stall).
    pub fn observe_stall_ms(&mut self, elapsed_since_last_cb_ms: u64, now_ms: u64) -> WedgeAction {
        if elapsed_since_last_cb_ms > HARD_STALL_MS {
            self.request_auto_reset(
                WedgeTrigger::HardCallbackStall {
                    stall_ms: elapsed_since_last_cb_ms,
                },
                now_ms,
            )
        } else {
            WedgeAction::Healthy
        }
    }

    /// Handle an official ASIO `kAsioResetRequest` or `kAsioResyncRequest`.
    pub fn observe_asio_request(&mut self, is_resync: bool, now_ms: u64) -> WedgeAction {
        let trig = if is_resync {
            WedgeTrigger::AsioResyncRequest
        } else {
            WedgeTrigger::AsioResetRequest
        };
        self.request_auto_reset(trig, now_ms)
    }

    /// 1-Tap Manual `RESET DRIVER` override (always honors operator intent and resets circuit breaker).
    pub fn manual_reset(&mut self) -> WedgeAction {
        self.circuit_open = false;
        self.auto_reset_timestamps_ms.clear();
        self.last_payload_hash = None;
        self.identical_nonzero_streak = 0;
        WedgeAction::AutoResetAndResumePart(WedgeTrigger::ManualOverride)
    }

    /// Notify detector that the audio interface reconnected cleanly.
    pub fn on_interface_reconnected(&mut self) {
        self.circuit_open = false;
        self.last_payload_hash = None;
        self.identical_nonzero_streak = 0;
    }

    /// True if the 2-in-30s anti-loop circuit breaker has tripped.
    #[inline]
    pub fn is_circuit_open(&self) -> bool {
        self.circuit_open
    }

    fn request_auto_reset(&mut self, trigger: WedgeTrigger, now_ms: u64) -> WedgeAction {
        let cutoff = now_ms.saturating_sub(CIRCUIT_BREAKER_WINDOW_MS);
        while let Some(&ts) = self.auto_reset_timestamps_ms.front() {
            if ts < cutoff {
                self.auto_reset_timestamps_ms.pop_front();
            } else {
                break;
            }
        }

        if self.auto_reset_timestamps_ms.len() >= CIRCUIT_BREAKER_MAX_RESETS {
            self.circuit_open = true;
            return WedgeAction::CircuitBreakerTripped {
                probe_interval_ms: RECONNECT_PROBE_INTERVAL_MS,
            };
        }

        self.auto_reset_timestamps_ms.push_back(now_ms);
        WedgeAction::AutoResetAndResumePart(trigger)
    }
}
