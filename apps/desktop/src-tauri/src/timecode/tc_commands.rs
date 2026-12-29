//! Timecode panel commands, plus the engine glue that feeds the master clock (`tc_engine`),
//! publishes it to LTC OUT and keeps it on disk across restarts.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rr_timecode::{FrameRate, Timecode, UserBits};
use serde::Deserialize;
use tauri::State;

use crate::audio::live_dsp_bridge::LiveLtcSnapshot;
use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::{
    DesktopEngine, BANNER_FPS_MISMATCH, BANNER_LTC_LOST, BANNER_TC_DRIFT,
};
use crate::cart::types::FullStateDto;
use crate::timecode::ltc_out::LtcTarget;
use crate::timecode::mtc_in;
use crate::timecode::tc_clock::{local_date_time_strings, parse_frame_rate, tc_str_to_samples};
use crate::timecode::tc_engine::{TapPos, TcInput, TcReading};
use crate::timecode::tc_settings::{TcMode, TcSettings, UbitsConfig};

const SAVE_EVERY: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TcAction {
    /// Type in a timecode.
    Set {
        tc: String,
    },
    /// Match the wall clock.
    SetToNow,
    Nudge {
        frames: i32,
    },
    /// Take LTC once, on the next good frame.
    Jam,
}

/// Lost sound has been replaced with silence by then: what still differs is the LTC.
const LOST_SOUND_BACK_SECS: u64 = 3;

fn unix_us() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_micros() as u64)
}

impl DesktopEngine {
    /// Load the saved mode, user bits and clock, and start saving changes.
    pub fn restore_tc(&mut self, settings: TcSettings) {
        let rate = parse_frame_rate(&self.state.fps);
        self.tc.restore(settings, rate, unix_us());
        self.skip_recovered_take();
        self.auto_roll.set_enabled(self.tc.settings.auto_roll);
        self.tc_saved.on = true;
        self.tc_saved.at = Some((Instant::now(), self.tc.source()));
        self.sync_tc_state();
    }

    fn skip_recovered_take(&mut self) {
        let newest = self.state.takes.first();
        let Some(t) = newest.filter(|t| Some(&t.id) == self.recovered_takes.last()) else {
            return;
        };
        let sr = self.effective_sample_rate();
        if let Ok(start) = tc_str_to_samples(&t.tc_start, &self.state.fps, sr) {
            let frames = (t.duration_secs * f64::from(sr)).round() as u64;
            self.tc.continue_after(start, frames);
        }
    }

    fn sync_tc_state(&mut self) {
        self.state.tc_mode = self.tc.settings.mode;
        self.state.ubits_config = self.tc.settings.ubits.clone();
        self.update_tc();
    }

    /// Bring the master clock up to now and mirror it into the shared state.
    pub(crate) fn update_tc(&mut self) -> TcReading {
        let rate = parse_frame_rate(&self.state.fps);
        let sample_rate = self.effective_sample_rate();
        let live = self.audio.live_active;
        let channel = self.ltc_input_channel();
        self.audio.talkback.keep_timecode_clean(channel);
        if live {
            self.audio.live_dsp.set_frame_rate(rate);
            self.audio
                .live_dsp
                .set_ltc_channel(self.ltc_input_channel());
        }
        let tap = live.then(|| self.audio.live_dsp.position()).flatten();
        let ltc = live.then(|| self.outside_tc(tap));
        self.warn_about_ltc_rate(ltc.as_ref().and_then(|l| l.rate?.other_than(rate)));
        let tod = self.clock.tod_samples_since_midnight(sample_rate);
        // Read after the tap, so the capture position is never "in the future".
        let now = Instant::now();
        let pos = tap.unwrap_or(TapPos {
            live: false,
            generation: 0,
            abs: self.audio.live_dsp.abs_frames(),
            at: now,
            sample_rate,
        });
        let reading = self.tc.tick(&TcInput {
            pos,
            ltc: ltc.as_ref().and_then(|l| l.anchor.as_ref()),
            ltc_channel: ltc.as_ref().and_then(|l| l.channel_index),
            rate,
            tod: tod * f64::from(pos.sample_rate) / f64::from(sample_rate.max(1)),
            now,
        });
        let (date, _) = local_date_time_strings(self.clock.utc_offset_secs());
        let bits = self
            .tc
            .settings
            .ubits
            .resolve(self.tc.ltc_user_bits(), &self.state.roll, &date);
        self.state.timecode = reading.timecode.clone();
        self.state.tc_source = reading.source.clone();
        self.state.tc_locked = reading.locked;
        self.state.tc_status = reading.status.to_owned();
        self.state.user_bits = bits.to_spaced_hex();
        reading
    }

    /// The timecode from outside: over MIDI if that is chosen, else from the LTC input.
    pub(crate) fn outside_tc(&self, pos: Option<TapPos>) -> LiveLtcSnapshot {
        let mut midi = mtc_in::lock(&self.mtc);
        if midi.is_on() {
            return midi.as_ltc(parse_frame_rate(&self.state.fps), pos);
        }
        self.audio.live_dsp.ltc_snapshot()
    }

    /// There is somewhere for timecode to come in.
    pub(crate) fn has_tc_input(&self) -> bool {
        self.ltc_input_channel().is_some() || mtc_in::lock(&self.mtc).is_on()
    }

    /// What the timecode from outside is called.
    pub(crate) fn tc_name(&self) -> &'static str {
        match mtc_in::lock(&self.mtc).is_on() {
            true => "MIDI TIMECODE",
            false => "LTC",
        }
    }

    /// Q8: never change the project's rate, but never call a wrong one locked without a word.
    pub(crate) fn warn_about_ltc_rate(&mut self, other: Option<FrameRate>) {
        let follows = matches!(self.tc.settings.mode, TcMode::FollowLtc | TcMode::JamOnce);
        match other.filter(|_| follows) {
            Some(ltc) => self.push_banner(
                "WARNING",
                BANNER_FPS_MISMATCH,
                &format!(
                    "FPS MISMATCH: the {} runs at {}, the project at {}. Change one of them before you roll",
                    self.tc_name(),
                    ltc.label(),
                    self.state.fps
                ),
            ),
            None => self.clear_banner(BANNER_FPS_MISMATCH),
        }
    }

    /// Per-tick side effects: steer LTC OUT, warn about a loss while rolling, save the clock.
    pub(crate) fn publish_tc(&mut self, r: &TcReading) {
        let target = LtcTarget {
            tr: r.tr,
            sample_rate: self.tc.sample_rate(),
            at: r.at,
            rate: parse_frame_rate(&self.state.fps),
            user_bits: UserBits::parse_hex(&self.state.user_bits).unwrap_or(UserBits::ZERO),
            running: r.running,
        };
        if let Ok(mut mixer) = self.audio_out.mixer.try_lock() {
            mixer.set_ltc_target(target);
        }
        let warn = if !self.is_recording() {
            None
        } else if self.tc.jumped_in_take(LOST_SOUND_BACK_SECS) {
            Some(format!(
                "TC JUMPED: the {} moved while rolling. This take keeps the TC it started with",
                self.tc_name()
            ))
        } else if self.tc.lost_in_take && !r.locked && !self.auto_roll.ends_the_take() {
            Some(format!(
                "{} LOST — still rolling, counting on from the last good frame",
                self.tc_name()
            ))
        } else {
            None
        };
        match warn {
            Some(text) => self.push_banner("WARNING", BANNER_LTC_LOST, &text),
            None => self.clear_banner(BANNER_LTC_LOST),
        }
        match self.tc.drift_in_take().filter(|_| self.is_recording()) {
            Some(d) => {
                let text = format!(
                    "TC DRIFT: the {} is {} of this take. Give both the same word clock, or make shorter takes",
                    self.tc_name(),
                    d.in_words()
                );
                self.push_banner("WARNING", BANNER_TC_DRIFT, &text);
            }
            None => self.clear_banner(BANNER_TC_DRIFT),
        }
        if self.tc_saved.on && self.tc_save_due() {
            self.save_tc();
        }
    }

    /// Every 30 s, and at once when LTC takes over: a crash soon after must still know about it.
    fn tc_save_due(&self) -> bool {
        self.tc_saved
            .at
            .is_none_or(|(at, source)| at.elapsed() >= SAVE_EVERY || source != self.tc.source())
    }

    fn save_tc(&mut self) {
        self.tc_saved.at = Some((Instant::now(), self.tc.source()));
        let mut tc = self.tc.settings.clone();
        tc.saved = self.tc.saved(&self.state.fps, unix_us());
        // Off the meter thread: a slow system disk must never stall the display.
        crate::system::stay_alive::start("tc-save", move || {
            if let Err(e) = crate::system::app_settings::update(|s| s.tc = tc) {
                crate::system::error_log::note_error("could not save timecode settings", e);
            }
        });
    }

    fn tc_unlocked(&self) -> Result<(), String> {
        if self.is_recording() {
            return Err("Live-Roll Lock: timecode cannot change while recording".into());
        }
        Ok(())
    }

    pub fn set_tc_config(&mut self, mode: TcMode, ubits: UbitsConfig) -> Result<(), String> {
        self.tc_unlocked()?;
        let ubits = ubits.validated()?;
        self.clock.resync();
        self.update_tc();
        // Pressing TIME OF DAY again sets it from the computer clock again.
        let same = mode == self.tc.settings.mode && ubits == self.tc.settings.ubits;
        if same && mode == TcMode::TimeOfDay {
            self.tc.rejam_tod();
        }
        self.tc.set_mode(mode);
        self.tc.settings.ubits = ubits;
        self.tc_saved.at = None;
        self.sync_tc_state();
        Ok(())
    }

    pub fn tc_action(&mut self, action: &TcAction) -> Result<(), String> {
        self.tc_unlocked()?;
        self.clock.resync();
        self.update_tc();
        match action {
            TcAction::Set { tc } => {
                let rate = parse_frame_rate(&self.state.fps);
                let parsed = Timecode::parse(tc.trim(), rate).map_err(|_| {
                    format!(
                        "'{}' is not a valid timecode at {} fps",
                        tc.trim(),
                        self.state.fps
                    )
                })?;
                self.tc.set_timecode(parsed)?;
            }
            TcAction::SetToNow => self.tc.set_to_wall_clock()?,
            TcAction::Nudge { frames } => self.tc.nudge(*frames)?,
            TcAction::Jam => self.tc.jam(),
        }
        self.tc_saved.at = None;
        self.sync_tc_state();
        Ok(())
    }

    /// True once after the clock jumped, when it is safe to restamp Always-Record.
    pub fn take_tc_moved(&mut self) -> bool {
        self.tc.take_moved()
    }
}

fn with_engine(
    engine: &Arc<Mutex<DesktopEngine>>,
    f: impl FnOnce(&mut DesktopEngine) -> Result<(), String>,
) -> Result<FullStateDto, String> {
    let mut g = crate::system::stay_alive::lock(engine);
    f(&mut g)?;
    Ok(g.state.clone())
}

#[tauri::command]
pub fn set_tc_config(
    engine: State<'_, SharedEngine>,
    mode: TcMode,
    ubits: UbitsConfig,
) -> Result<FullStateDto, String> {
    with_engine(&engine.0, |g| g.set_tc_config(mode, ubits))
}

#[tauri::command]
pub fn tc_action(
    engine: State<'_, SharedEngine>,
    action: TcAction,
) -> Result<FullStateDto, String> {
    with_engine(&engine.0, |g| g.tc_action(&action))
}

#[cfg(test)]
#[path = "tc_commands_tests.rs"]
mod tests;
