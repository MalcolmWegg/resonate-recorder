//! What goes wrong while the cart runs is on the screen, and the picture of the meters.

use super::{
    DesktopEngine, BANNER_ALWAYS_RECORD, BANNER_AUDIO_DEVICE, BANNER_AUDIO_OPEN, BANNER_AUDIO_RATE,
    BANNER_AUDIO_RESTART, BANNER_DROPOUT, BANNER_NO_INPUT, BANNER_REC_FAIL, BANNER_SIDE_FAULT,
    BANNER_TAKE_LOG, BANNER_TONE,
};
use crate::audio::audio_io::InputRestarts;
use crate::cart::types::{BannerDto, MeterFrameDto};
use crate::takes::persistence_bridge::save_error;

impl DesktopEngine {
    /// The tone could not be started: say so, instead of showing it as active.
    pub(super) fn check_tone(&mut self) {
        if let Some(why) = self.playback.tone_problem() {
            self.state.tone_active = false;
            self.tone.set_active(false);
            self.push_banner("WARNING", BANNER_TONE, &format!("NO 1 kHz TONE: {why}"));
            self.bump_state_rev();
        }
    }

    /// A drive that let the rolling take down.
    pub(super) fn warn_about_failed_drives(&mut self) {
        let Some(status) = self.recorder.active_status() else {
            return;
        };
        if let Some(e) = status.primary_error() {
            self.push_banner("CRITICAL", BANNER_REC_FAIL, &e);
        }
        if let Some(e) = status.backup_error() {
            self.warn_about_backup(&e);
        }
    }

    /// The take log is only a list, but losing it silently would be bad.
    pub(super) fn warn_about_saving(&mut self) {
        match save_error() {
            Some(e) => self.push_banner(
                "WARNING",
                BANNER_TAKE_LOG,
                &format!("TAKE LOG NOT SAVED: {e}. The recordings themselves are not affected"),
            ),
            None => self.clear_banner(BANNER_TAKE_LOG),
        }
    }

    /// Of one track, or of all.
    pub fn clear_clips(&mut self, channel: Option<usize>) {
        self.meters.clear_clips(channel);
    }

    pub fn set_meter_ballistics(&mut self, decay_db_per_sec: f32, peak_hold_secs: f32) {
        self.meters.set_ballistics(decay_db_per_sec, peak_hold_secs);
    }

    pub(super) fn loss(&self, dropped: u64) -> String {
        let left_out = &self.audio.health.left_out;
        let hole = left_out.load(std::sync::atomic::Ordering::Relaxed);
        let hole = self.dropped_ms(hole.saturating_sub(self.rolling.left_out_base));
        let ms = self.dropped_ms(dropped);
        if hole == 0 {
            return format!("~{ms} ms lost, replaced with silence");
        }
        let secs = hole / 1000;
        format!("~{ms} ms lost. A pause of {secs} s is left out: the sound after it stands {secs} s too early in the file")
    }

    pub(super) fn dropped_ms(&self, samples: u64) -> u64 {
        let channels = self.audio.active_channels.max(1) as u64;
        samples / channels * 1000 / u64::from(self.rolling.sample_rate.max(1))
    }

    /// Since the last take began. A restart can be over before anyone has read why.
    pub(super) fn restarted(&self) -> Option<String> {
        let InputRestarts { count, why, .. } = self.audio.health.restarts();
        let times = count.saturating_sub(self.rolling.restarts_base);
        (times > 0).then(|| format!("AUDIO INPUT RESTARTED {times} x (last time: {why})"))
    }

    /// The driver says one sample rate and the interface runs at another one.
    pub(super) fn warn_about_the_rate(&mut self) {
        let runs_at = &self.audio.health.runs_at;
        match runs_at.load(std::sync::atomic::Ordering::Relaxed) {
            hz if hz > 0 && self.audio.live_active => {
                let said = self.audio.active_sample_rate;
                self.push_banner(
                    "CRITICAL",
                    BANNER_AUDIO_RATE,
                    &format!("WRONG SAMPLE RATE: the interface runs at about {hz} Hz, its driver says {said} Hz. Pitch and length of recordings are wrong. Set {said} Hz in the driver's panel and in Windows, then select the interface again"),
                );
            }
            _ => self.clear_banner(BANNER_AUDIO_RATE),
        }
    }

    /// Raise/clear backend health banners from live telemetry.
    pub(super) fn update_health_banners(
        &mut self,
        stream_error: Option<String>,
        dropped_total: u64,
    ) {
        match stream_error.filter(|_| self.audio.live_active) {
            Some(e) => {
                let msg = if self.is_recording() {
                    format!("AUDIO INPUT LOST WHILE RECORDING: {e}")
                } else {
                    format!("Audio input error: {e} — reselect the interface")
                };
                self.push_banner("CRITICAL", BANNER_AUDIO_DEVICE, &msg);
            }
            None => self.clear_banner(BANNER_AUDIO_DEVICE),
        }
        self.warn_about_the_rate();
        let fault = self.audio.health.side_fault();
        match fault.filter(|_| self.audio.live_active) {
            Some(what) => self.push_banner(
                "CRITICAL",
                BANNER_SIDE_FAULT,
                &format!("A FAULT INSIDE THE RECORDER: {what}. Recording goes on, and it is tried again by itself"),
            ),
            None => self.clear_banner(BANNER_SIDE_FAULT),
        }
        if let Some(msg) = self.restarted() {
            self.push_banner("WARNING", BANNER_AUDIO_RESTART, &msg);
        }
        if self.audio.live_active && self.audio.frames_captured() > 0 {
            self.clear_banner(BANNER_AUDIO_OPEN);
            self.clear_banner(BANNER_NO_INPUT);
        }
        if self.is_recording() {
            let dropped = dropped_total.saturating_sub(self.rolling.drop_base);
            if dropped > 0 {
                self.push_banner(
                    "CRITICAL",
                    BANNER_DROPOUT,
                    &format!("AUDIO DROPOUT IN THIS TAKE: {}", self.loss(dropped)),
                );
            }
            self.warn_about_failed_drives();
        }
        // The drive has caught up: closing works again.
        let guarded = self.state.banners.iter().any(|b| b.code == "CLOSE_GUARD");
        if guarded && !self.is_recording() && !self.recorder.must_stay_open() {
            self.clear_banner("CLOSE_GUARD");
            self.bump_state_rev();
        }
        self.warn_about_slow_drives();
        self.warn_about_saving();
        match self.always_record.alert() {
            Some(e) => self.push_banner("CRITICAL", BANNER_ALWAYS_RECORD, &e),
            None => self.clear_banner(BANNER_ALWAYS_RECORD),
        }
    }

    pub fn tick_meters(&mut self) -> MeterFrameDto {
        let telemetry = self.audio.live_active.then(|| self.audio.telemetry());
        let reading = self.update_tc();
        self.publish_tc(&reading);
        self.publish_monitor();
        self.check_tone();

        let (dpc_peak, dpc_p99, dpc_sev) = telemetry
            .as_ref()
            .map(|t| (t.dpc_peak_us, t.dpc_p99_us, t.dpc_severity))
            .unwrap_or((0, 0, "NONE"));
        self.state.dpc_peak_us = u64::from(dpc_peak);
        self.state.dpc_p99_us = u64::from(dpc_p99);
        self.state.dpc_severity = dpc_sev.into();

        let (stream_error, dropped_total) = telemetry
            .as_ref()
            .map(|t| (t.stream_error.clone(), t.dropped_samples))
            .unwrap_or((None, 0));
        self.update_health_banners(stream_error, dropped_total);

        let mut frame = self
            .meters
            .tick(&self.state.tracks, &self.audio, reading.timecode);
        frame.frames_recorded = self
            .recorder
            .active_status()
            .map(|s| s.frames_written())
            .unwrap_or(0);
        frame.rec_sample_rate = self.rolling.sample_rate;
        frame.dpc_peak_us = self.state.dpc_peak_us;
        frame.dpc_p99_us = self.state.dpc_p99_us;
        frame.dpc_severity = self.state.dpc_severity.clone();
        frame.tc_source = reading.source;
        frame.tc_locked = reading.locked;
        frame.tc_status = reading.status.to_owned();
        frame.user_bits = self.state.user_bits.clone();
        frame.banners = self.state.banners.clone();
        frame.state_rev = self.state_rev;
        frame
    }

    pub fn push_banner(&mut self, severity: &str, code: &str, message: &str) {
        if let Some(b) = self.state.banners.iter_mut().find(|b| b.code == code) {
            b.severity = severity.into();
            b.message = message.into();
            return;
        }
        self.state.banners.push(BannerDto {
            id: format!("b-{code}"),
            severity: severity.into(),
            code: code.into(),
            message: message.into(),
        });
    }

    pub fn clear_banner(&mut self, code: &str) {
        self.state.banners.retain(|b| b.code != code);
    }
}
