//! Live audio DSP bridge for `apps/desktop`:
//! - Rolling Pre-Roll & Time-Machine RAM ring buffer (`Q12`, `Q54`)
//! - Live hardware SMPTE 12M LTC decoder (`rr-timecode::LtcDecoder`)
//! - Real OS audio callback jitter / DPC telemetry (`Instant` inter-arrival delta)

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;

use rr_timecode::{FrameRate, LtcDecoder};

const MAX_RING_SECS: usize = 60;
const JITTER_WINDOW: usize = 128;

#[derive(Debug, Clone)]
pub struct LiveDspSnapshot {
    pub ltc_timecode: Option<String>,
    pub ltc_locked: bool,
    pub dpc_peak_us: u32,
    pub dpc_p99_us: u32,
    pub dpc_severity: String,
    pub buffered_secs: u32,
}

struct LiveDspInner {
    sample_rate: u32,
    channels: usize,
    ring: VecDeque<f32>,
    ltc_channel_index: usize,
    ltc_decoder: Option<LtcDecoder>,
    last_ltc_tc: Option<String>,
    last_ltc_at: Option<Instant>,
    last_callback_at: Option<Instant>,
    jitter_samples_us: VecDeque<u32>,
    dpc_peak_us: u32,
}

/// Shared live audio tap fed directly from the `cpal` capture callback.
pub struct LiveDspTap {
    inner: Mutex<LiveDspInner>,
}

impl LiveDspTap {
    pub fn new(ltc_channel_index: usize) -> Self {
        Self {
            inner: Mutex::new(LiveDspInner {
                sample_rate: 48_000,
                channels: 2,
                ring: VecDeque::new(),
                ltc_channel_index,
                ltc_decoder: LtcDecoder::new(48_000, FrameRate::Fps23_976).ok(),
                last_ltc_tc: None,
                last_ltc_at: None,
                last_callback_at: None,
                jitter_samples_us: VecDeque::with_capacity(JITTER_WINDOW),
                dpc_peak_us: 0,
            }),
        }
    }

    /// Reset callback timing & LTC decoder when opening a new audio stream.
    pub fn configure_stream(&self, channels: usize, sample_rate: u32) {
        if let Ok(mut g) = self.inner.lock() {
            g.channels = channels.max(1);
            g.sample_rate = sample_rate.max(8_000);
            g.ring.clear();
            g.ltc_decoder = LtcDecoder::new(g.sample_rate, FrameRate::Fps23_976).ok();
            g.last_callback_at = None;
            g.jitter_samples_us.clear();
            g.dpc_peak_us = 0;
        }
    }

    /// Feed one `cpal` interleaved callback buffer into the rolling ring, LTC decoder & jitter tracker.
    pub fn push_callback(&self, interleaved: &[f32], channels: usize, sample_rate: u32) {
        let Ok(mut g) = self.inner.try_lock() else {
            return;
        };
        let ch = channels.max(1);
        let sr = sample_rate.max(8_000);
        let frames = interleaved.len() / ch;
        if frames == 0 {
            return;
        }

        // 1. Measure real OS audio callback inter-arrival jitter vs expected buffer period
        let now = Instant::now();
        if let Some(prev) = g.last_callback_at {
            let elapsed_us = now.duration_since(prev).as_micros() as i64;
            let expected_us = (frames as i64 * 1_000_000) / sr as i64;
            let jitter_us = (elapsed_us - expected_us).unsigned_abs().min(50_000) as u32;
            if g.jitter_samples_us.len() >= JITTER_WINDOW {
                g.jitter_samples_us.pop_front();
            }
            g.jitter_samples_us.push_back(jitter_us);
            if jitter_us > g.dpc_peak_us {
                g.dpc_peak_us = jitter_us;
            }
        }
        g.last_callback_at = Some(now);

        // 2. Append to rolling Pre-Roll / Time-Machine RAM ring (capped to MAX_RING_SECS)
        let max_samples = sr as usize * ch * MAX_RING_SECS;
        if g.ring.len() + interleaved.len() > max_samples {
            let overflow = (g.ring.len() + interleaved.len()).saturating_sub(max_samples);
            for _ in 0..overflow.min(g.ring.len()) {
                g.ring.pop_front();
            }
        }
        g.ring.extend(interleaved.iter().copied());

        // 3. Feed LTC channel into zero-alloc SMPTE 12M LtcDecoder
        let ltc_ch = g.ltc_channel_index;
        if ltc_ch < ch {
            if let Some(ref mut dec) = g.ltc_decoder {
                let mut decoded_tc: Option<String> = None;
                for frame in interleaved.chunks_exact(ch) {
                    if let Some(f) = dec.process_sample(frame[ltc_ch]) {
                        decoded_tc = Some(f.frame.tc.to_string());
                    }
                }
                if let Some(tc) = decoded_tc {
                    g.last_ltc_tc = Some(tc);
                    g.last_ltc_at = Some(now);
                }
            }
        }
    }

    /// Snapshot the last `secs` of interleaved audio from the rolling ring (for Pre-Roll or Time-Machine).
    pub fn snapshot_last_secs(&self, secs: u32) -> (Vec<f32>, usize, u32) {
        let Ok(g) = self.inner.lock() else {
            return (Vec::new(), 2, 48_000);
        };
        let want = (secs as usize)
            .saturating_mul(g.sample_rate as usize)
            .saturating_mul(g.channels);
        let take = want.min(g.ring.len());
        let start = g.ring.len().saturating_sub(take);
        let data = g.ring.iter().skip(start).copied().collect();
        (data, g.channels, g.sample_rate)
    }

    /// Read current live LTC lock + real measured callback jitter/DPC telemetry.
    pub fn snapshot_telemetry(&self) -> LiveDspSnapshot {
        let Ok(g) = self.inner.lock() else {
            return LiveDspSnapshot {
                ltc_timecode: None,
                ltc_locked: false,
                dpc_peak_us: 0,
                dpc_p99_us: 0,
                dpc_severity: "GREEN".into(),
                buffered_secs: 0,
            };
        };
        let ltc_fresh = g
            .last_ltc_at
            .map(|t| t.elapsed().as_millis() < 1500)
            .unwrap_or(false);
        let mut sorted: Vec<u32> = g.jitter_samples_us.iter().copied().collect();
        sorted.sort_unstable();
        let p99 = if sorted.is_empty() {
            0
        } else {
            let idx = ((sorted.len() * 99) / 100).min(sorted.len() - 1);
            sorted[idx]
        };
        let severity = if p99 >= 1000 || g.dpc_peak_us >= 2000 {
            "RED"
        } else if p99 >= 500 || g.dpc_peak_us >= 1000 {
            "AMBER"
        } else {
            "GREEN"
        };
        let buffered_secs = if g.sample_rate > 0 && g.channels > 0 {
            (g.ring.len() / (g.sample_rate as usize * g.channels)) as u32
        } else {
            0
        };
        LiveDspSnapshot {
            ltc_timecode: if ltc_fresh { g.last_ltc_tc.clone() } else { None },
            ltc_locked: ltc_fresh,
            dpc_peak_us: g.dpc_peak_us,
            dpc_p99_us: p99,
            dpc_severity: severity.into(),
            buffered_secs,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rr_timecode::{LtcSynth, Timecode};

    #[test]
    fn decodes_live_ltc_and_drains_preroll_ring() {
        let tap = LiveDspTap::new(0);
        tap.configure_stream(1, 48_000);
        let mut synth = LtcSynth::new(48_000, FrameRate::Fps23_976).expect("synth");
        let mut samples = Vec::new();
        for f in 0..8 {
            let tc = Timecode::new(1, 2, 3, f);
            samples.extend(synth.render_frame(tc, 0.8).expect("render"));
        }
        for chunk in samples.chunks(512) {
            tap.push_callback(chunk, 1, 48_000);
        }
        let snap = tap.snapshot_telemetry();
        assert!(snap.ltc_locked, "expected live LTC lock");
        assert!(snap.ltc_timecode.as_deref().unwrap_or("").starts_with("01:02:03:"));
        let (buf, ch, sr) = tap.snapshot_last_secs(2);
        assert_eq!(ch, 1);
        assert_eq!(sr, 48_000);
        assert!(!buf.is_empty());
    }
}
