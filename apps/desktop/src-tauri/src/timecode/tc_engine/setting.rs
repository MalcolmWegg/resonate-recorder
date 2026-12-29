//! Setting the clock: mode, value, jam, nudge, frame rate.

use super::run_clock::{RunClock, STALL};
use super::{position_tc, tc_position, TcEngine};
use crate::timecode::tc_clock::tc_day_samples;
use crate::timecode::tc_settings::{SavedTc, TcMode, TcSettings};
use rr_timecode::{FrameRate, Timecode};

/// A held LTC / jam clock older than this is not trusted after an app restart.
pub(super) const RESTORE_MAX_SECS: u64 = 12 * 3600;

/// Closest timecode that exists at `rate` (frame number in range, not a dropped number).
pub(super) fn nearest_valid(tc: Timecode, rate: FrameRate) -> Timecode {
    let ff = tc.frames.min(rate.nominal_fps() - 1);
    let tc = Timecode::new(tc.hours, tc.minutes, tc.seconds, ff);
    if tc.is_valid_for(rate) {
        tc
    } else {
        Timecode::new(tc.hours, tc.minutes, tc.seconds, 2)
    }
}

impl TcEngine {
    /// Bring back mode, user bits and the running clock saved by the last session.
    pub fn restore(&mut self, settings: TcSettings, rate: FrameRate, unix_us: u64) {
        let mut next = Self::new(settings, rate);
        if let Some(saved) = next.settings.saved.clone() {
            let away_us = unix_us.saturating_sub(saved.unix_us);
            let usable = match next.settings.mode {
                TcMode::FreeRun | TcMode::RecRun => true,
                TcMode::FollowLtc | TcMode::JamOnce => {
                    saved.from_ltc && away_us < RESTORE_MAX_SECS * 1_000_000
                }
                TcMode::TimeOfDay => false,
            };
            if usable {
                let sr = f64::from(next.last_pos.sample_rate);
                let from = crate::timecode::tc_clock::parse_frame_rate(&saved.fps);
                let tr = saved.tc_us as f64 * 1e-6 * sr;
                if next.settings.mode == TcMode::RecRun {
                    next.rec_tr = tr;
                } else {
                    let tr = tr + away_us as f64 * 1e-6 * sr;
                    next.clock = Some(RunClock::new(tr, next.last_pos));
                    next.from_ltc = saved.from_ltc;
                    next.restored = true;
                    next.jam_pending = false;
                }
                next.rate = from;
                next.change_rate(rate);
            }
            next.lost_ltc = saved.from_ltc && next.clock.is_none();
        }
        *self = next;
    }

    /// Snapshot of the clock for the settings file.
    pub fn saved(&self, fps: &str, unix_us: u64) -> Option<SavedTc> {
        if self.waiting_for_ltc() {
            // Another restart must still know that LTC is missing.
            return self.settings.saved.clone();
        }
        let sr = f64::from(self.last_pos.sample_rate.max(1));
        let day = tc_day_samples(self.rate, self.last_pos.sample_rate) as f64;
        let tr = match self.settings.mode {
            TcMode::TimeOfDay => return None,
            TcMode::RecRun => self.rec_clock.map_or(self.rec_tr, |c| self.now_tr(&c)),
            _ => self.clock.map(|c| self.now_tr(&c))?,
        };
        Some(SavedTc {
            tc_us: (tr.rem_euclid(day) / sr * 1e6).round() as u64,
            unix_us,
            fps: fps.to_owned(),
            from_ltc: self.from_ltc,
        })
    }

    /// A new project frame rate keeps the digits on the display, not the elapsed seconds.
    pub(super) fn change_rate(&mut self, rate: FrameRate) {
        if rate == self.rate {
            return;
        }
        let old = self.rate;
        let sr = self.last_pos.sample_rate;
        let convert = |tr: f64| -> f64 {
            let tc = position_tc(tr, old, sr);
            tc_position(nearest_valid(tc, rate), rate, sr).unwrap_or(tr)
        };
        if let Some(c) = self.clock.as_mut() {
            c.tr = convert(c.tr);
        }
        self.rec_tr = convert(self.rec_tr);
        self.tod = None;
        self.rate = rate;
        // Same digits, another sample position: Always-Record has to be stamped again.
        self.moved = true;
    }

    /// Set the time of day from the computer clock again at the next [`Self::tick`].
    pub fn rejam_tod(&mut self) {
        self.wall.rejam();
        self.tod = None;
        self.moved = true;
    }

    /// Change mode; the display carries on from wherever it is.
    pub fn set_mode(&mut self, mode: TcMode) {
        if mode == self.settings.mode {
            return;
        }
        let here = match self.settings.mode {
            TcMode::RecRun => Some(self.rec_tr),
            TcMode::TimeOfDay => None,
            _ => self.clock.map(|c| self.now_tr(&c)),
        };
        let tr = here.unwrap_or_else(|| self.tod_tr());
        match mode {
            TcMode::RecRun => self.rec_tr = self.snap(tr),
            TcMode::FreeRun => self.set_clock(tr),
            // Without a clock of our own these fall back to time of day until LTC arrives.
            TcMode::FollowLtc | TcMode::JamOnce => match here {
                Some(tr) => self.set_clock(tr),
                None => self.clock = None,
            },
            TcMode::TimeOfDay => {
                self.clock = None;
                self.rejam_tod();
            }
        }
        self.jam_pending = mode == TcMode::JamOnce;
        self.from_ltc = false;
        self.lost_ltc = false;
        self.following = false;
        self.moved = true;
        self.settings.mode = mode;
    }

    pub(super) fn set_clock(&mut self, tr: f64) {
        let mut pos = self.last_pos;
        if !pos.live || self.last_now.saturating_duration_since(pos.at) >= STALL {
            pos.at = self.last_now;
        }
        self.clock = Some(RunClock::new(tr, pos));
        self.restored = false;
        self.moved = true;
    }

    pub(super) fn snap(&self, tr: f64) -> f64 {
        let sr = self.last_pos.sample_rate;
        tc_position(position_tc(tr, self.rate, sr), self.rate, sr).unwrap_or(tr)
    }

    /// Set the custom TC. From an LTC or time-of-day mode this switches to Free Run.
    pub fn set_timecode(&mut self, tc: Timecode) -> Result<(), String> {
        let tr = tc_position(tc, self.rate, self.last_pos.sample_rate)
            .ok_or_else(|| "That timecode does not exist at this frame rate".to_owned())?;
        if self.settings.mode == TcMode::RecRun {
            self.rec_tr = tr;
        } else {
            self.set_mode(TcMode::FreeRun);
            self.set_clock(tr);
            self.from_ltc = false;
        }
        Ok(())
    }

    /// Set the digits to the wall clock (`HH:MM:SS` match a watch at this moment).
    pub fn set_to_wall_clock(&mut self) -> Result<(), String> {
        let secs = self.last_tod / f64::from(self.last_pos.sample_rate.max(1));
        let s = secs.max(0.0) as u64 % 86_400;
        let ff = (secs.fract() * f64::from(self.rate.nominal_fps())) as u8;
        let tc = Timecode::new((s / 3600) as u8, (s / 60 % 60) as u8, (s % 60) as u8, ff);
        self.set_timecode(nearest_valid(tc, self.rate))
    }

    /// Move the custom TC by whole frames.
    pub fn nudge(&mut self, frames: i32) -> Result<(), String> {
        let spf = self
            .rate
            .samples_per_frame_f64(self.last_pos.sample_rate)
            .map_err(|e| e.to_string())?;
        let by = f64::from(frames) * spf;
        let day = tc_day_samples(self.rate, self.last_pos.sample_rate) as f64;
        match self.settings.mode {
            TcMode::RecRun => self.rec_tr = self.snap((self.rec_tr + by + 1.0).rem_euclid(day)),
            TcMode::FreeRun => {
                if let Some(c) = self.clock.as_mut() {
                    c.tr = (c.tr + by).rem_euclid(day);
                    self.moved = true;
                }
            }
            _ => return Err("Nudge works in Free Run and Record Run".into()),
        }
        Ok(())
    }

    /// Jam again from the next good LTC frame.
    pub fn jam(&mut self) {
        self.set_mode(TcMode::JamOnce);
        self.jam_pending = true;
    }
}
