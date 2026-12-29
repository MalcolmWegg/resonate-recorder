//! The cart's one master timecode clock (`docs/TIMECODE_AND_ROLL.md` §7).
//!
//! Every mode ends up as "TC position X at capture sample Y", so the display, the WAV
//! TimeReference and LTC OUT can never disagree. The clock runs on the audio sample counter
//! while an interface is open, and on the OS monotonic clock across interface restarts.

mod setting;

mod run_clock;
use run_clock::{RunClock, STALL};

use std::time::{Duration, Instant};

use rr_timecode::{FrameRate, Timecode, UserBits};

use crate::audio::live_dsp_bridge::LtcAnchor;
use crate::timecode::mtc_in::MIDI_CHANNEL;
use crate::timecode::tc_clock::{ltc_time_reference_at, tc_day_samples};
use crate::timecode::tc_drift::{Drift, DriftWatch};
use crate::timecode::tc_settings::{TcMode, TcSettings};
use crate::timecode::tod_run::TodRun;

/// The computer clock is off by more than a frame for this long before time of day follows it.
const TOD_SETTLE: Duration = Duration::from_secs(10);

/// Take note (and Sound Report flag) for LTC loss during a take (Q7).
pub const LTC_LOST_NOTE: &str = "LTC FREE-RUN";

/// Where the live capture stream is right now (read under one lock, so the fields agree).
#[derive(Debug, Clone, Copy)]
pub struct TapPos {
    /// An interface is open and delivering audio.
    pub live: bool,
    /// Changes whenever the stream is reopened and `abs` restarts from zero.
    pub generation: u32,
    /// Absolute capture frames pushed so far.
    pub abs: u64,
    /// When `abs` was reached (delivery hiccups smoothed out).
    pub at: Instant,
    pub sample_rate: u32,
}

/// What the cart currently displays, records and sends out as timecode.
#[derive(Debug, Clone, PartialEq)]
pub struct TcReading {
    pub timecode: String,
    pub source: String,
    /// Short badge text (`TC LOCKED`, `JAMMED`, `LTC LOST`, ...).
    pub status: &'static str,
    pub locked: bool,
    /// TC position in samples since 00:00:00:00 at instant `at`.
    pub tr: f64,
    pub at: Instant,
    pub running: bool,
}

/// One tick's worth of inputs.
pub struct TcInput<'a> {
    pub pos: TapPos,
    pub ltc: Option<&'a LtcAnchor>,
    pub ltc_channel: Option<usize>,
    pub rate: FrameRate,
    /// Time of day (samples since local midnight) right now.
    pub tod: f64,
    pub now: Instant,
}

pub struct TcEngine {
    pub settings: TcSettings,
    clock: Option<RunClock>,
    rate: FrameRate,
    last_pos: TapPos,
    /// Computer clock at the last tick (samples since local midnight).
    last_tod: f64,
    /// Time of day by the computer clock: what [`Self::tod`] is set from.
    wall: TodRun,
    /// Time of day as shown, recorded and sent out. It counts samples like every other clock,
    /// so a take, the display and LTC OUT cannot drift apart.
    tod: Option<RunClock>,
    /// The computer clock has been off since then, by at least this much (samples).
    tod_off: Option<(Instant, f64)>,
    last_now: Instant,
    /// LTC is present and being followed right now.
    following: bool,
    /// The clock came from LTC at some point (so losing it is a "loss").
    from_ltc: bool,
    jam_pending: bool,
    restored: bool,
    /// The last session ran on LTC, and its clock could not be brought back.
    lost_ltc: bool,
    ltc_bits: Option<UserBits>,
    /// Record Run position (samples) while stopped; `Some(clock)` while rolling.
    rec_tr: f64,
    rec_clock: Option<RunClock>,
    rolling: bool,
    /// LTC dropped out while the current take was rolling (Q7 sound report note).
    pub lost_in_take: bool,
    /// ... and came back before its end: a hole, not the camera that was cut.
    pub back_in_take: bool,
    /// How far LTC has moved away from the rolling take (samples), and the capture frame at
    /// which it did. The file cannot follow.
    jump: Option<(f64, u64)>,
    /// The timecode of the rolling take, by its samples alone, and what it was at the start.
    take_clock: Option<(RunClock, f64)>,
    drift: DriftWatch,
    /// The clock jumped (jam, new TC, new mode) since [`Self::take_moved`] was last asked.
    moved: bool,
    /// Runs with the input in every mode, only to notice gaps.
    sound: RunClock,
}

impl TcEngine {
    pub fn new(settings: TcSettings, rate: FrameRate) -> Self {
        let now = Instant::now();
        let pos = TapPos {
            live: false,
            generation: 0,
            abs: 0,
            at: now,
            sample_rate: 48_000,
        };
        Self {
            jam_pending: settings.mode == TcMode::JamOnce,
            settings,
            clock: None,
            rate,
            last_pos: pos,
            last_tod: 0.0,
            wall: TodRun::default(),
            tod: None,
            tod_off: None,
            last_now: now,
            following: false,
            from_ltc: false,
            restored: false,
            lost_ltc: false,
            ltc_bits: None,
            rec_tr: 0.0,
            rec_clock: None,
            rolling: false,
            lost_in_take: false,
            back_in_take: false,
            jump: None,
            take_clock: None,
            drift: DriftWatch::default(),
            moved: false,
            sound: RunClock::new(0.0, pos),
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.last_pos.sample_rate
    }

    /// LTC no longer runs with the rolling take, and has not for the last `secs`.
    ///
    /// Sound that got lost shows as a jump too, until the recorder has put silence in its
    /// place a second or two later: then both agree again and the file is right.
    pub fn jumped_in_take(&self, secs: u64) -> bool {
        self.jump.is_some_and(|(_, since)| {
            self.last_pos.abs.saturating_sub(since) >= secs * u64::from(self.last_pos.sample_rate)
        })
    }

    /// LTC has slowly run away from the rolling (or just ended) take.
    pub fn drift_in_take(&self) -> Option<Drift> {
        self.drift.drift()
    }

    /// True once after a jump; held back while a take rolls.
    pub fn take_moved(&mut self) -> bool {
        !self.rolling && std::mem::take(&mut self.moved)
    }

    /// What the running clock comes from: `Some(true)` = LTC, `Some(false)` = set by hand.
    pub fn source(&self) -> Option<bool> {
        self.clock.map(|_| self.from_ltc)
    }

    /// Time of day stands in for the LTC the last session ran on, until LTC arrives again.
    pub fn waiting_for_ltc(&self) -> bool {
        let wants = matches!(self.settings.mode, TcMode::FollowLtc | TcMode::JamOnce);
        wants && self.lost_ltc && self.clock.is_none()
    }

    /// Clock position at the last tick, bridging a stalled input with the OS clock.
    fn now_tr(&self, c: &RunClock) -> f64 {
        let idle = self.last_now.saturating_duration_since(c.pos.at);
        if c.pos.live && idle < STALL {
            c.tr
        } else {
            c.tr + idle.as_secs_f64() * f64::from(c.pos.sample_rate)
        }
    }

    /// Count on in samples. Between takes the computer clock (which is kept right over the day)
    /// wins over the sound card once they are more than a frame apart; never during a take.
    fn run_tod(&mut self, input: &TcInput<'_>) {
        let sr = input.pos.sample_rate;
        // `tod` is now; the capture position was reached a moment ago.
        let ago = input.now.saturating_duration_since(input.pos.at);
        let wall = self.wall.step(input.tod, input.rate, sr) - ago.as_secs_f64() * f64::from(sr);
        let Some(c) = self.tod.as_mut() else {
            self.tod = Some(RunClock::new(wall, input.pos));
            self.tod_off = None;
            return;
        };
        c.advance(input.pos);
        let off = wall - c.tr;
        if self.rolling || off.abs() * input.rate.exact_fps_f64() <= f64::from(sr) {
            self.tod_off = None;
            return;
        }
        match self
            .tod_off
            .filter(|(_, least)| (*least > 0.0) == (off > 0.0))
        {
            None => self.tod_off = Some((input.now, off)),
            Some((since, least)) => {
                let least = if off.abs() < least.abs() { off } else { least };
                self.tod_off = Some((since, least));
                if input.now.saturating_duration_since(since) >= TOD_SETTLE {
                    c.tr += least;
                    self.tod_off = None;
                    self.moved = true;
                }
            }
        }
    }

    fn tod_tr(&self) -> f64 {
        self.tod.map_or(0.0, |c| self.now_tr(&c))
    }

    pub fn tick(&mut self, input: &TcInput<'_>) -> TcReading {
        let sr = input.pos.sample_rate;
        self.last_now = input.now;
        self.change_rate(input.rate);
        // Always-Record has to be stamped again after a gap that nothing filled.
        self.moved |= self.sound.advance(input.pos);
        if let Some(c) = self.clock.as_mut() {
            c.advance(input.pos);
        }
        if let Some(c) = self.rec_clock.as_mut() {
            c.advance(input.pos);
        }
        if let Some((c, _)) = self.take_clock.as_mut() {
            c.advance(input.pos);
        }
        if sr != self.last_pos.sample_rate {
            self.rec_tr *= f64::from(sr) / f64::from(self.last_pos.sample_rate.max(1));
        }
        self.last_pos = input.pos;
        self.last_tod = input.tod;
        self.run_tod(input);
        self.take_ltc(input);

        let day = tc_day_samples(input.rate, sr) as f64;
        let ltc_name = match input.ltc_channel {
            Some(MIDI_CHANNEL) => "MIDI TC".to_owned(),
            Some(c) => format!("LTC IN {}", c + 1),
            None => "LTC".to_owned(),
        };
        let running = |c: &RunClock| (self.now_tr(c), self.clock_instant(c));
        let midi = input.ltc_channel == Some(MIDI_CHANNEL);
        let say = |ltc: &'static str, over_midi| if midi { over_midi } else { ltc };
        let (tr, at, status, source, locked, runs) = match (self.settings.mode, &self.clock) {
            (TcMode::RecRun, _) => match &self.rec_clock {
                Some(c) => {
                    let (tr, at) = running(c);
                    (tr, at, "REC RUN", "REC RUN".to_owned(), false, true)
                }
                None => (
                    self.rec_tr,
                    input.now,
                    "REC RUN",
                    "REC RUN (stopped)".to_owned(),
                    false,
                    false,
                ),
            },
            (TcMode::TimeOfDay, _) | (_, None) => {
                let status = match self.settings.mode {
                    TcMode::JamOnce => say("WAITING LTC", "WAITING MIDI TC"),
                    TcMode::FollowLtc => say("NO LTC", "NO MIDI TC"),
                    _ => "TIME OF DAY",
                };
                let source = "TOD (system clock)".to_owned();
                let (tr, at) = self.tod.as_ref().map_or((0.0, input.now), running);
                (tr, at, status, source, false, true)
            }
            (mode, Some(c)) => {
                let (tr, at) = running(c);
                let (status, source, locked) = match mode {
                    _ if self.following => ("TC LOCKED", ltc_name, true),
                    TcMode::FreeRun if self.restored => {
                        ("FREE-RUN", "CUSTOM (after restart)".to_owned(), false)
                    }
                    TcMode::FreeRun => ("FREE-RUN", "CUSTOM".to_owned(), false),
                    _ if self.restored => (
                        "RE-JAM",
                        "FREE-RUN (after restart — re-jam)".to_owned(),
                        false,
                    ),
                    TcMode::JamOnce if self.jam_pending => (
                        say("WAITING LTC", "WAITING MIDI TC"),
                        "FREE-RUN until timecode comes".to_owned(),
                        false,
                    ),
                    TcMode::JamOnce => ("JAMMED", "JAMMED — FREE-RUN".to_owned(), true),
                    _ if self.from_ltc => {
                        let lost = say("LTC LOST", "MIDI TC LOST");
                        (lost, format!("{lost} — FREE-RUN"), false)
                    }
                    _ => (say("NO LTC", "NO MIDI TC"), "FREE-RUN".to_owned(), false),
                };
                (tr, at, status, source, locked, true)
            }
        };
        let tr = tr.rem_euclid(day);
        TcReading {
            timecode: position_tc(tr, input.rate, sr).format(input.rate),
            source,
            status,
            locked,
            tr,
            at,
            running: runs,
        }
    }

    fn clock_instant(&self, c: &RunClock) -> Instant {
        let idle = self.last_now.saturating_duration_since(c.pos.at);
        if c.pos.live && idle < STALL {
            c.pos.at
        } else {
            self.last_now
        }
    }

    /// Follow or jam from incoming LTC as the mode asks.
    fn take_ltc(&mut self, input: &TcInput<'_>) {
        let was = self.following;
        self.following = false;
        let wants = match self.settings.mode {
            TcMode::FollowLtc => true,
            // Never move a running take's clock: a pending jam waits for the cut.
            TcMode::JamOnce => self.jam_pending && !self.rolling,
            _ => false,
        };
        let tr = input
            .ltc
            .filter(|_| wants)
            .and_then(|a| ltc_time_reference_at(a, input.pos.abs, input.pos.sample_rate));
        if let (Some(anchor), Some(tr)) = (input.ltc, tr) {
            let before = self.clock.or(self.tod).map_or(0.0, |c| c.tr);
            let spf = f64::from(input.pos.sample_rate) / input.rate.exact_fps_f64();
            // The short way round, so that midnight is not a jump.
            let day = tc_day_samples(input.rate, input.pos.sample_rate) as f64;
            let jump = (tr as f64 - before + day / 2.0).rem_euclid(day) - day / 2.0;
            if jump.abs() > spf {
                self.moved = true;
                if self.rolling {
                    let (far, since) = self.jump.unwrap_or((0.0, input.pos.abs));
                    let far = far + jump;
                    self.jump = (far.abs() > spf).then_some((far, since));
                }
            }
            // A jump is told as one.
            if let Some((c, start)) = self.take_clock.filter(|_| self.jump.is_none()) {
                let off = (tr as f64 - c.tr + day / 2.0).rem_euclid(day) - day / 2.0;
                let (abs, sr) = (input.pos.abs, input.pos.sample_rate);
                self.drift.look(off, c.tr - start, spf, abs, sr);
            }
            self.clock = Some(RunClock::new(tr as f64, input.pos));
            self.ltc_bits = Some(anchor.user_bits).filter(|b| *b != UserBits::ZERO);
            self.from_ltc = true;
            self.restored = false;
            self.jam_pending = false;
            self.following = self.settings.mode == TcMode::FollowLtc;
        }
        if was && !self.following && self.rolling {
            self.lost_in_take = true;
        }
        self.back_in_take |= self.lost_in_take && self.following;
    }

    /// TC position of capture frame `abs` for files stamped outside a normal take.
    /// Record Run has no TC between takes, so those files carry time of day instead.
    pub fn position_at(&self, abs: u64) -> u64 {
        let sr = self.last_pos.sample_rate;
        let day = tc_day_samples(self.rate, sr) as f64;
        let clock = match (self.settings.mode, &self.clock) {
            (TcMode::TimeOfDay | TcMode::RecRun, _) | (_, None) => &self.tod,
            (_, own) => own,
        };
        let tr = clock.as_ref().map_or(0.0, |c| c.at_abs(abs));
        tr.rem_euclid(day).floor() as u64
    }

    /// Start of a take whose first sample is capture frame `abs`; returns its TimeReference.
    pub fn take_started(&mut self, abs: u64) -> u64 {
        self.rolling = true;
        self.lost_in_take = false;
        self.back_in_take = false;
        self.jump = None;
        self.drift = DriftWatch::default();
        let own = self.clock.filter(|_| self.following);
        self.take_clock = own.map(|c| (c, c.tr));
        if self.settings.mode != TcMode::RecRun {
            return self.position_at(abs);
        }
        let start = self.rec_tr.round();
        let tr = start + self.last_pos.abs as f64 - abs as f64;
        self.rec_clock = Some(RunClock::new(tr, self.last_pos));
        start as u64
    }

    /// End of a take of `frames` samples. Record Run stops on the next whole TC frame.
    pub fn take_ended(&mut self, frames: u64) {
        self.rolling = false;
        self.take_clock = None;
        if self.rec_clock.take().is_some() {
            let sr = self.last_pos.sample_rate;
            let day = tc_day_samples(self.rate, sr) as f64;
            let end = self.rec_tr.round() + frames as f64;
            let spf = self.rate.samples_per_frame_f64(sr).unwrap_or(1.0);
            // The epsilon keeps a take that already ends on a frame from gaining one.
            let whole = (end / spf - 1e-3).ceil().max(0.0) as u64;
            self.rec_tr = self
                .rate
                .samples_for_frame_count(whole, sr)
                .map_or(end, |s| s as f64)
                .rem_euclid(day);
        }
    }

    /// Record Run after a restart: go on behind a take that was cut off, `frames` samples from
    /// `start`. The clock was saved for the last time while that take was still rolling.
    pub fn continue_after(&mut self, start: u64, frames: u64) {
        let end = (start + frames) as f64;
        if self.settings.mode == TcMode::RecRun && end > self.rec_tr {
            self.rec_tr = start as f64;
            self.rec_clock = Some(RunClock::new(self.rec_tr, self.last_pos));
            self.take_ended(frames);
        }
    }

    /// User bits of incoming LTC, kept after a jam or a loss.
    pub fn ltc_user_bits(&self) -> Option<UserBits> {
        matches!(self.settings.mode, TcMode::FollowLtc | TcMode::JamOnce)
            .then_some(self.ltc_bits)
            .flatten()
    }
}

fn position_tc(tr: f64, rate: FrameRate, sr: u32) -> Timecode {
    let day = tc_day_samples(rate, sr) as f64;
    let spf = rate.samples_per_frame_f64(sr).unwrap_or(1.0);
    // Frame starts are rounded to whole samples, hence the half sample before flooring.
    Timecode::from_frame_count(((tr.rem_euclid(day) + 0.51) / spf) as u64, rate)
}

fn tc_position(tc: Timecode, rate: FrameRate, sr: u32) -> Option<f64> {
    tc.to_time_reference(rate, sr).ok().map(|t| t as f64)
}

#[cfg(test)]
#[path = "tc_engine_tests.rs"]
mod tests;
