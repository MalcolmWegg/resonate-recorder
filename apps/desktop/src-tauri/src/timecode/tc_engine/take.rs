//! Where a take begins in time, and whether the clock moved during it.

use super::run_clock::RunClock;
use super::TcEngine;
use crate::timecode::tc_clock::tc_day_samples;
use crate::timecode::tc_drift::{Drift, DriftWatch};
use crate::timecode::tc_settings::TcMode;

impl TcEngine {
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
}
