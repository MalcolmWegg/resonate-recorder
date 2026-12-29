//! Live audio DSP bridge for `apps/desktop`, fed by the capture worker thread (never the
//! real-time callback):
//! - Rolling Pre-Roll & Time-Machine RAM ring buffer (`Q12`, `Q54`), memory-capped
//! - Live hardware SMPTE 12M LTC decoder (`rr-timecode::LtcDecoder`) with a sample-accurate
//!   anchor (absolute capture frame <-> timecode) used for BEXT `TimeReference`.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use rr_timecode::{FrameRate, LtcDecoder, Timecode, UserBits};

use crate::audio::audio_io::side_job::SideJob;
use crate::audio::block_clock::BlockClock;
use crate::timecode::tc_engine::TapPos;

const MAX_RING_SECS: usize = 60;
/// Hard cap on RAM used by the rolling ring (64 Mi samples = 256 MiB of `f32`).
const MAX_RING_SAMPLES: usize = 64 * 1024 * 1024;
/// LTC is considered locked while a frame decoded within this window.
const LTC_FRESH_MS: u128 = 1500;
/// Frames counted to measure the LTC's frame rate. Two seconds tell 23.976 from 24.
const LTC_RATE_FRAMES: u32 = 48;

/// Frame rate of the incoming LTC, counted against the sound card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LtcRate {
    pub fps: f64,
    pub drop_frame: bool,
}

impl LtcRate {
    /// The rate the LTC really has, if that is not the project's.
    pub fn other_than(self, project: FrameRate) -> Option<FrameRate> {
        let off = |r: FrameRate| (self.fps / r.exact_fps_f64() - 1.0).abs();
        FrameRate::ALL
            .into_iter()
            .filter(|r| match r {
                FrameRate::Fps29_97Df => self.drop_frame,
                FrameRate::Fps29_97Ndf => !self.drop_frame,
                _ => true,
            })
            .min_by(|a, b| off(*a).total_cmp(&off(*b)))
            .filter(|r| *r != project)
    }
}

/// Frames that followed each other without a hole: end of the first and the last, and how many.
#[derive(Debug, Clone, Copy, Default)]
struct FrameRun {
    first: u64,
    last: u64,
    frames: u32,
}

/// Last decoded LTC frame and where it started in the absolute capture stream.
#[derive(Debug, Clone, Copy)]
pub struct LtcAnchor {
    pub tc: Timecode,
    pub rate: FrameRate,
    /// Absolute capture frame index (since stream open) at which this LTC frame began.
    pub abs_frame: u64,
    pub user_bits: UserBits,
}

#[derive(Debug, Clone)]
pub struct LiveLtcSnapshot {
    pub anchor: Option<LtcAnchor>,
    pub rate: Option<LtcRate>,
    pub locked: bool,
    pub channel_index: Option<usize>,
    pub buffered_secs: u32,
}

struct LiveDspInner {
    sample_rate: u32,
    channels: usize,
    ring: VecDeque<f32>,
    ring_cap: usize,
    ltc_channel_index: Option<usize>,
    ltc_rate: FrameRate,
    ltc_decoder: Option<LtcDecoder>,
    /// Absolute capture frame at which the current decoder instance started counting samples.
    decoder_base_abs: u64,
    /// Absolute capture frame the decoder has to be given next.
    decoder_next_abs: u64,
    ltc_job: SideJob,
    #[cfg(test)]
    ltc_breaks: bool,
    /// Absolute capture frames pushed so far (since `configure_stream`).
    abs_frames: u64,
    last_ltc: Option<LtcAnchor>,
    last_ltc_at: Option<Instant>,
    /// Previous decoded frame: a frame only counts once it follows on from this one, so a
    /// garbled frame while a cable is pulled can never move the clock.
    prev_ltc: Option<Timecode>,
    ltc_run: FrameRun,
    ltc_seen: Option<LtcRate>,
    generation: u32,
    clock: BlockClock,
}

impl LiveDspInner {
    /// A new decoder, for sound from the absolute frame `from` on.
    fn rebuild_decoder(&mut self, from: u64) {
        self.ltc_decoder = LtcDecoder::new(self.sample_rate, self.ltc_rate).ok();
        (self.decoder_base_abs, self.decoder_next_abs) = (from, from);
        self.last_ltc = None;
        self.last_ltc_at = None;
        self.prev_ltc = None;
        self.ltc_run = FrameRun::default();
        self.ltc_seen = None;
    }

    fn decode_ltc(&mut self, used: &[f32], ch: usize, ltc_ch: usize, from: u64) {
        if self.decoder_next_abs != from {
            // It has missed sound, so it could not say where in the sound a frame lies.
            self.rebuild_decoder(from);
        }
        let next = from + (used.len() / ch) as u64;
        // Until this block is done the decoder counts as behind, so a fault in it starts a new one.
        self.decoder_next_abs = u64::MAX;
        #[cfg(test)]
        assert!(!self.ltc_breaks, "LTC fault on purpose");
        let base = self.decoder_base_abs;
        let rate = self.ltc_rate;
        let hz = f64::from(self.sample_rate);
        let Some(dec) = self.ltc_decoder.as_mut() else {
            self.decoder_next_abs = next;
            return;
        };
        let mut found: Option<LtcAnchor> = None;
        let mut prev = self.prev_ltc;
        let (mut run, mut seen) = (self.ltc_run, self.ltc_seen);
        for frame in used.chunks_exact(ch) {
            if let Some(f) = dec.process_sample(frame[ltc_ch]) {
                let tc = f.frame.tc;
                if prev.and_then(|p| p.next_frame(rate).ok()) == Some(tc) {
                    found = Some(LtcAnchor {
                        tc,
                        rate,
                        abs_frame: base.saturating_add(f.frame_start_sample),
                        user_bits: f.frame.user_bits,
                    });
                }
                prev = Some(tc);

                let end = f.frame_end_sample;
                let step = end.saturating_sub(run.last) as f64 * f.measured_fps / hz;
                if run.last > 0 && (step - 1.0).abs() < 0.01 {
                    run.last = end;
                    run.frames += 1;
                } else {
                    run = FrameRun {
                        first: end,
                        last: end,
                        frames: 0,
                    };
                }
                if run.frames >= LTC_RATE_FRAMES {
                    let secs = (run.last - run.first) as f64 / hz;
                    seen = Some(LtcRate {
                        fps: f64::from(run.frames) / secs,
                        drop_frame: f.frame.drop_frame,
                    });
                    run.first = end;
                    run.frames = 0;
                }
            }
        }
        self.decoder_next_abs = next;
        self.prev_ltc = prev;
        (self.ltc_run, self.ltc_seen) = (run, seen);
        if let Some(a) = found {
            self.last_ltc = Some(a);
            self.last_ltc_at = Some(Instant::now());
        }
    }
}

/// Shared live tap; written by the capture worker, read by UI/commands.
pub struct LiveDspTap {
    inner: Mutex<LiveDspInner>,
}

fn ring_capacity(sample_rate: u32, channels: usize) -> usize {
    (sample_rate as usize)
        .saturating_mul(channels.max(1))
        .saturating_mul(MAX_RING_SECS)
        .min(MAX_RING_SAMPLES)
}

impl LiveDspTap {
    pub fn new(ltc_channel_index: Option<usize>) -> Self {
        Self {
            inner: Mutex::new(LiveDspInner {
                sample_rate: 48_000,
                channels: 2,
                ring: VecDeque::new(),
                ring_cap: ring_capacity(48_000, 2),
                ltc_channel_index,
                ltc_rate: FrameRate::Fps23_976,
                ltc_decoder: LtcDecoder::new(48_000, FrameRate::Fps23_976).ok(),
                decoder_base_abs: 0,
                decoder_next_abs: 0,
                ltc_job: SideJob::default(),
                #[cfg(test)]
                ltc_breaks: false,
                abs_frames: 0,
                last_ltc: None,
                last_ltc_at: None,
                prev_ltc: None,
                ltc_run: FrameRun::default(),
                ltc_seen: None,
                generation: 0,
                clock: BlockClock::default(),
            }),
        }
    }

    /// Reset ring & LTC decoder when opening a new audio stream.
    pub fn configure_stream(&self, channels: usize, sample_rate: u32) {
        let mut g = self.open();
        g.channels = channels.max(1);
        g.sample_rate = sample_rate.max(8_000);
        g.ring_cap = ring_capacity(g.sample_rate, g.channels);
        g.ring = VecDeque::with_capacity(g.ring_cap);
        g.abs_frames = 0;
        g.generation = g.generation.wrapping_add(1);
        g.clock = BlockClock::default();
        g.ltc_job = SideJob::default();
        g.rebuild_decoder(0);
    }

    /// Select which hardware input channel carries LTC (`None` disables decoding).
    pub fn set_ltc_channel(&self, channel: Option<usize>) {
        let mut g = self.open();
        if g.ltc_channel_index != channel {
            g.ltc_channel_index = channel;
            let from = g.abs_frames;
            g.ltc_job = SideJob::default();
            g.rebuild_decoder(from);
        }
    }

    /// Set the project frame rate used to interpret incoming LTC.
    pub fn set_frame_rate(&self, rate: FrameRate) {
        let mut g = self.open();
        if g.ltc_rate != rate {
            g.ltc_rate = rate;
            let from = g.abs_frames;
            g.ltc_job = SideJob::default();
            g.rebuild_decoder(from);
        }
    }

    /// A fault elsewhere while this was locked must not stop the timecode and the pre-roll: every
    /// change below leaves the ring and its count fit for use.
    fn open(&self) -> MutexGuard<'_, LiveDspInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Feed one contiguous, frame-aligned interleaved block (capture worker thread only).
    /// Returns the absolute frame it begins at, and whether reading the LTC works.
    pub fn push_block(&self, interleaved: &[f32]) -> (u64, bool) {
        let mut guard = self.open();
        let g = &mut *guard;
        let ch = g.channels.max(1);
        let frames = interleaved.len() / ch;
        let block_start_abs = g.abs_frames;
        if frames == 0 {
            return (block_start_abs, !g.ltc_job.is_failing());
        }
        let used = &interleaved[..frames * ch];

        // Counted before anything else: timecode and pre-roll hang on it.
        g.abs_frames = block_start_abs + frames as u64;

        // 1. Rolling Pre-Roll / Time-Machine RAM ring (bulk trim, capacity pre-reserved).
        let cap = g.ring_cap;
        if used.len() >= cap {
            g.ring.clear();
            g.ring.extend(used[used.len() - cap..].iter().copied());
        } else {
            let overflow = (g.ring.len() + used.len()).saturating_sub(cap);
            if overflow > 0 {
                let n = overflow.min(g.ring.len());
                g.ring.drain(..n);
            }
            g.ring.extend(used.iter().copied());
        }
        let secs = frames as f64 / f64::from(g.sample_rate);
        g.clock.push(secs, Instant::now());

        // 2. LTC decode on the configured channel with absolute-frame anchoring. A fault in it
        // stays in it: the decoder starts afresh, and without LTC the timecode counts on.
        if let Some(ltc_ch) = g.ltc_channel_index.filter(|&c| c < ch) {
            let mut job = std::mem::take(&mut g.ltc_job);
            let rate = g.sample_rate;
            job.run(frames as u64, rate, || {
                g.decode_ltc(used, ch, ltc_ch, block_start_abs)
            });
            g.ltc_job = job;
        }
        (block_start_abs, !g.ltc_job.is_failing())
    }

    /// Snapshot the last `secs` of interleaved audio from the rolling ring (frame-aligned).
    pub fn snapshot_last_secs(&self, secs: u32) -> (Vec<f32>, usize, u32) {
        let (data, ch, sr, _) = self.snapshot_tail(secs);
        (data, ch, sr)
    }

    /// Like [`Self::snapshot_last_secs`], plus the absolute capture frame just past the last
    /// returned sample (taken under the same lock, so the two always agree).
    pub fn snapshot_tail(&self, secs: u32) -> (Vec<f32>, usize, u32, u64) {
        self.tail(|sample_rate| u64::from(secs) * u64::from(sample_rate))
    }

    /// The last `frames` frames, and the absolute frame just past them.
    pub fn snapshot_last(&self, frames: u64) -> (Vec<f32>, u64) {
        let (data, _, _, end) = self.tail(|_| frames);
        (data, end)
    }

    fn tail(&self, frames: impl Fn(u32) -> u64) -> (Vec<f32>, usize, u32, u64) {
        let g = self.open();
        let ch = g.channels.max(1);
        let want = usize::try_from(frames(g.sample_rate)).unwrap_or(usize::MAX);
        let want = want.saturating_mul(ch);
        let take = want.min(g.ring.len());
        let take = take - take % ch;
        let start = g.ring.len() - take;
        let data = g.ring.range(start..).copied().collect();
        (data, ch, g.sample_rate, g.abs_frames)
    }

    /// Frames captured after absolute frame `since_abs` (at most `max_frames`), plus channel
    /// count, sample rate and the absolute frame just past the data. Copies only new audio;
    /// after a stream restart (counter went back) it returns nothing and the new position.
    pub fn snapshot_since(&self, since_abs: u64, max_frames: usize) -> (Vec<f32>, usize, u32, u64) {
        let g = self.open();
        let ch = g.channels.max(1);
        let fresh = g
            .abs_frames
            .saturating_sub(since_abs)
            .min(max_frames as u64) as usize;
        let take = fresh.min(g.ring.len() / ch);
        let start = g.ring.len() - take * ch;
        (
            g.ring.range(start..).copied().collect(),
            ch,
            g.sample_rate,
            g.abs_frames,
        )
    }

    /// Absolute capture frames pushed so far.
    pub fn abs_frames(&self) -> u64 {
        self.open().abs_frames
    }

    /// Capture position and when it was reached (`None` until the first block arrives).
    pub fn position(&self) -> Option<TapPos> {
        let g = self.open();
        Some(TapPos {
            live: true,
            generation: g.generation,
            abs: g.abs_frames,
            at: g.clock.at()?,
            sample_rate: g.sample_rate,
        })
    }

    /// Current LTC lock state and last anchor.
    pub fn ltc_snapshot(&self) -> LiveLtcSnapshot {
        let g = self.open();
        let fresh = g
            .last_ltc_at
            .map(|t| t.elapsed().as_millis() < LTC_FRESH_MS)
            .unwrap_or(false);
        let per_sec = (g.sample_rate as usize)
            .saturating_mul(g.channels.max(1))
            .max(1);
        LiveLtcSnapshot {
            anchor: if fresh { g.last_ltc } else { None },
            rate: g.ltc_seen.filter(|_| fresh),
            locked: fresh,
            channel_index: g.ltc_channel_index,
            buffered_secs: (g.ring.len() / per_sec) as u32,
        }
    }
}

#[cfg(test)]
impl LiveDspTap {
    /// The LTC decoder has a fault with every block, or no more.
    pub fn break_ltc(&self, broken: bool) {
        self.open().ltc_breaks = broken;
    }

    /// Something had a fault while it held the lock.
    pub fn poison(&self) {
        let fault = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _held = self.open();
            panic!("on purpose");
        }));
        assert!(fault.is_err() && self.inner.is_poisoned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rr_timecode::LtcSynth;

    #[test]
    fn decodes_live_ltc_with_absolute_anchor_and_drains_preroll_ring() {
        let tap = LiveDspTap::new(Some(0));
        tap.configure_stream(1, 48_000);
        let mut synth = LtcSynth::new(48_000, FrameRate::Fps23_976).expect("synth");
        let mut samples = Vec::new();
        for f in 0..8 {
            let tc = Timecode::new(1, 2, 3, f);
            samples.extend(synth.render_frame(tc, 0.8).expect("render"));
        }
        for chunk in samples.chunks(512) {
            tap.push_block(chunk);
        }
        let snap = tap.ltc_snapshot();
        assert!(snap.locked, "expected live LTC lock");
        let anchor = snap.anchor.expect("anchor");
        assert_eq!(
            (anchor.tc.hours, anchor.tc.minutes, anchor.tc.seconds),
            (1, 2, 3)
        );
        // 48 kHz @ 23.976 = 2002 samples per frame; anchor sits on that frame's start.
        let expected = u64::from(anchor.tc.frames) * 2002;
        assert!(
            anchor.abs_frame.abs_diff(expected) <= 64,
            "anchor {} vs expected {expected}",
            anchor.abs_frame
        );
        let (buf, ch, sr) = tap.snapshot_last_secs(2);
        assert_eq!(ch, 1);
        assert_eq!(sr, 48_000);
        assert_eq!(buf.len(), samples.len());
    }

    #[test]
    fn ltc_at_another_rate_than_the_project_is_named() {
        use FrameRate::*;
        for (project, ltc) in [
            (Fps23_976, Fps24),
            (Fps24, Fps23_976),
            (Fps23_976, Fps25),
            (Fps25, Fps24),
            (Fps24, Fps30),
            (Fps30, Fps29_97Ndf),
            (Fps29_97Ndf, Fps29_97Df),
            (Fps25, Fps25),
            (Fps29_97Df, Fps29_97Df),
        ] {
            let tap = LiveDspTap::new(Some(0));
            tap.configure_stream(1, 48_000);
            tap.set_frame_rate(project);
            let mut synth = LtcSynth::new(48_000, ltc).expect("synth");
            let mut tc = Timecode::new(1, 0, 0, 0);
            for _ in 0..120 {
                tap.push_block(&synth.render_frame(tc, 0.8).expect("render"));
                tc = tc.next_frame(ltc).expect("next");
            }
            let seen = tap.ltc_snapshot().rate.expect("measured");
            let named = seen.other_than(project);
            assert_eq!(named, (ltc != project).then_some(ltc), "{seen:?}");
        }
    }

    #[test]
    fn ring_is_capped_and_snapshot_is_frame_aligned() {
        let tap = LiveDspTap::new(None);
        tap.configure_stream(3, 8_000);
        let block = vec![0.25_f32; 3 * 8_000];
        for _ in 0..70 {
            tap.push_block(&block);
        }
        let (buf, ch, _) = tap.snapshot_last_secs(120);
        assert_eq!(ch, 3);
        assert_eq!(buf.len(), 3 * 8_000 * MAX_RING_SECS);
        assert_eq!(buf.len() % 3, 0);
        assert_eq!(tap.abs_frames(), 70 * 8_000);
    }

    /// The decoder has faults for a while, and the lock is poisoned: the count and the pre-roll
    /// miss nothing, and the LTC after it is placed exactly where it lies.
    #[test]
    fn a_fault_in_the_ltc_moves_neither_the_count_nor_the_timecode() {
        let tap = LiveDspTap::new(Some(0));
        tap.configure_stream(1, 48_000);
        tap.set_frame_rate(FrameRate::Fps25);
        let mut synth = LtcSynth::new(48_000, FrameRate::Fps25).expect("synth");
        let mut tc = Timecode::new(1, 0, 0, 0);
        let mut works = Vec::new();
        let mut last = Vec::new();
        for n in 0..500u64 {
            if n == 75 {
                tap.poison();
            }
            tap.break_ltc((75..125).contains(&n)); // two seconds
            last = synth.render_frame(tc, 0.8).expect("render");
            for part in last.chunks(441) {
                works.push(tap.push_block(part).1);
            }
            tc = tc.next_frame(FrameRate::Fps25).expect("next");
            assert_eq!(tap.abs_frames(), (n + 1) * 1920);
        }
        assert!(works.contains(&false) && works.ends_with(&[true]));
        let snap = tap.ltc_snapshot();
        let a = snap.anchor.expect("it reads again");
        let number = u64::from(a.tc.seconds) * 25 + u64::from(a.tc.frames);
        assert!(snap.locked && number >= 498, "{a:?}");
        assert!(a.abs_frame.abs_diff(number * 1920) <= 64, "{a:?}");
        assert_eq!(tap.snapshot_last(1920), (last, 500 * 1920));
    }
}
