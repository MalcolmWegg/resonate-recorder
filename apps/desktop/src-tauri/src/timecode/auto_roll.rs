//! AUTO-ROLL: a take begins when the camera's timecode starts, and ends when it stops
//! (`docs/TIMECODE_AND_ROLL.md` §4).
//!
//! It only ever reacts to a start. Timecode that runs already when it is switched on, or after
//! a STOP by hand, does not roll: many boxes run all day. A take begun by hand is never stopped.

use std::sync::{Arc, Mutex};

use rr_timecode::{
    AutoRollAction, AutoRollConfig, AutoRollMachine, AutoRollState, Timecode, TimecodeFrame,
    TimecodeSource,
};
use tauri::State;

use crate::audio::live_dsp_bridge::{LiveLtcSnapshot, LtcAnchor};
use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::FullStateDto;
use crate::timecode::tc_engine::TapPos;

pub const BANNER_AUTO_ROLL: &str = "AUTO_ROLL";
/// No new timecode frame for this long: it has stopped.
const STOPPED_MS: u64 = 500;
/// A start that failed is tried again as long as the timecode runs.
const TRY_AGAIN_MS: u64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Do {
    /// Record from this capture frame on, where the timecode began.
    Start(u64),
    Stop,
}

pub struct AutoRoll {
    pub enabled: bool,
    machine: AutoRollMachine,
    /// Nothing happens until the timecode has stood still once.
    wait_for_stop: bool,
    /// ... except once: a crash cut off a take of the camera, whose timecode may still run.
    carry_on: bool,
    /// The rolling take was begun by the timecode.
    rolling: bool,
    /// Start of the timecode run that is not being recorded yet, and when that was last tried.
    owed: Option<(u64, Option<u64>)>,
    /// The last frame of the timecode that runs now.
    last: Option<LtcAnchor>,
    /// Nothing has been heard since then.
    quiet_from: u64,
    /// Where this run of timecode began.
    began: u64,
    input: Option<usize>,
    clock: Clock,
}

/// The input's own time in ms, going on when the interface is opened again.
#[derive(Default)]
struct Clock {
    generation: u32,
    base: u64,
    now: u64,
}

impl Clock {
    /// `true` = the interface was opened again, capture frames count from zero.
    fn step(&mut self, pos: &TapPos) -> bool {
        let ms = pos.abs.saturating_mul(1_000) / u64::from(pos.sample_rate.max(1));
        let again = pos.generation != self.generation;
        if again {
            self.generation = pos.generation;
            self.base = self.now.saturating_sub(ms);
        }
        self.now = self.now.max(self.base + ms);
        again
    }
}

/// The same run of timecode: as many frames have passed as sound. A stop breaks that, a program
/// that looked away for a second does not.
fn goes_on(last: &LtcAnchor, now: &LtcAnchor, frame: f64) -> bool {
    let sound = now.abs_frame.saturating_sub(last.abs_frame) as f64;
    Timecode::signed_frame_delta(last.tc, now.tc, now.rate)
        .is_ok_and(|frames| (frames as f64 * frame - sound).abs() < 2.0 * frame)
}

fn machine() -> AutoRollMachine {
    AutoRollMachine::new(AutoRollConfig::default())
}

impl Default for AutoRoll {
    fn default() -> Self {
        Self {
            enabled: false,
            machine: machine(),
            wait_for_stop: true,
            carry_on: false,
            rolling: false,
            owed: None,
            last: None,
            quiet_from: 0,
            began: 0,
            input: None,
            clock: Clock::default(),
        }
    }
}

impl AutoRoll {
    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        self.rearm();
    }

    fn rearm(&mut self) {
        self.machine = machine();
        self.wait_for_stop = true;
        self.carry_on = false;
        self.rolling = false;
        self.owed = None;
    }

    /// REC was pressed: this take is not ours to end.
    pub fn begun_by_hand(&mut self) {
        self.rearm();
    }

    /// The take that rolled before a crash was the camera's: record if its timecode runs now.
    pub fn carry_on(&mut self) {
        self.carry_on = true;
    }

    pub fn hears_timecode(&self) -> bool {
        self.last.is_some()
    }

    /// The camera has begun this take, so it may also end it.
    pub fn ends_the_take(&self) -> bool {
        self.rolling
    }

    /// Take in what the input has brought. Returns a frame that was not there before.
    fn listen<'a>(&mut self, ltc: &'a LiveLtcSnapshot, pos: &TapPos) -> Option<&'a LtcAnchor> {
        let again = self.clock.step(pos);
        let now = self.clock.now;
        if again || ltc.channel_index != self.input {
            // A box that runs already must not look like one that starts.
            self.quiet_from = now;
            self.last = None;
            self.wait_for_stop |= ltc.channel_index != self.input && !self.rolling;
            self.input = ltc.channel_index;
        }
        let last = self.last.map(|l| l.abs_frame);
        let fresh = ltc.anchor.as_ref().filter(|a| Some(a.abs_frame) != last);
        if let Some(a) = fresh {
            let frame = a.rate.samples_per_frame_f64(pos.sample_rate).unwrap_or(0.0);
            if !self.last.is_some_and(|l| goes_on(&l, a, frame)) {
                // The first frame is only reported once the second one follows it.
                self.began = a.abs_frame.saturating_sub(frame.round() as u64);
            }
            self.last = Some(*a);
            self.quiet_from = now;
        } else if self.quiet_ms() > STOPPED_MS {
            self.last = None;
        }
        fresh
    }

    fn quiet_ms(&self) -> u64 {
        self.clock.now.saturating_sub(self.quiet_from)
    }

    /// One look at the timecode input. `recording`: a take rolls, whoever began it.
    pub fn step(&mut self, ltc: &LiveLtcSnapshot, pos: &TapPos, recording: bool) -> Option<Do> {
        if self.rolling && !recording && self.owed.is_none() {
            // Stopped by hand.
            self.rearm();
        }
        if !pos.live {
            // Nobody knows about the timecode: whatever rolls goes on.
            return None;
        }
        let fresh = self.listen(ltc, pos);
        if !self.enabled {
            return None;
        }
        if recording && !self.rolling {
            self.rearm();
            return None;
        }
        if self.carry_on && self.last.is_some() {
            self.carry_on = false;
            self.wait_for_stop = false;
        }
        if self.wait_for_stop {
            self.wait_for_stop = self.quiet_ms() <= STOPPED_MS;
            return None;
        }
        let now = self.clock.now;
        let action = match fresh {
            Some(a) => {
                let frame = TimecodeFrame {
                    tc: a.tc,
                    rate: a.rate,
                    user_bits: a.user_bits,
                    source: TimecodeSource::Ltc,
                    sample_position: Some(a.abs_frame),
                    color_frame: false,
                    clock_sync: false,
                };
                self.machine.on_frame(&frame, now).ok().flatten()
            }
            None => self.machine.poll(now),
        };
        match action {
            Some(AutoRollAction::StartRecording { .. }) => {
                self.rolling = true;
                self.owed = Some((self.began, None));
            }
            Some(AutoRollAction::StopRecording { .. }) => {
                self.rolling = false;
                self.machine = machine();
                return self.owed.take().is_none().then_some(Do::Stop);
            }
            _ => {}
        }
        let (_, tried) = self.owed?;
        let too_soon = tried.is_some_and(|at| now.saturating_sub(at) < TRY_AGAIN_MS);
        if too_soon || self.machine.state() != AutoRollState::Recording {
            return None;
        }
        // The run may have begun afresh since, with the interface opened again.
        self.owed = Some((self.began, Some(now)));
        Some(Do::Start(self.began))
    }

    pub fn started(&mut self) {
        self.owed = None;
    }

    /// For the screen.
    pub fn phase(&self, patched: bool, recording: bool) -> &'static str {
        match self.machine.state() {
            _ if !self.enabled => "off",
            AutoRollState::HoldOff if self.rolling && recording => "stopping",
            _ if self.rolling && recording => "rolling",
            _ if recording => "by_hand",
            _ if !patched => "no_input",
            _ if self.wait_for_stop && self.last.is_some() => "runs_already",
            _ => "armed",
        }
    }
}

impl DesktopEngine {
    pub fn set_auto_roll(&mut self, on: bool) {
        self.auto_roll.set_enabled(on);
        self.tc.settings.auto_roll = on;
        self.tc_saved.at = None;
        self.clear_banner(BANNER_AUTO_ROLL);
        self.show_auto_roll();
    }

    fn show_auto_roll(&mut self) {
        let phase = self
            .auto_roll
            .phase(self.has_tc_input(), self.is_recording());
        if self.state.auto_roll != phase {
            self.state.auto_roll = phase.to_owned();
            self.bump_state_rev();
        }
    }

    /// Follow the camera. Returns true when a take has been ended by it.
    pub(crate) fn follow_camera(&mut self) -> bool {
        let recording = self.is_recording();
        let pos = self.audio.live_dsp.position();
        let ltc = self.outside_tc(pos.map(|p| TapPos {
            live: self.audio.live_active,
            ..p
        }));
        let what = pos.and_then(|mut pos| {
            pos.live = self.audio.live_active;
            self.auto_roll.step(&ltc, &pos, recording)
        });
        let mut ended = false;
        match what {
            Some(Do::Start(from)) => match self.start_after_crash(from) {
                Ok(()) => {
                    self.auto_roll.started();
                    self.clear_banner(BANNER_AUTO_ROLL);
                    self.bump_state_rev();
                }
                Err(why) => {
                    let text = format!("AUTO-ROLL COULD NOT RECORD: {why}");
                    self.push_banner("CRITICAL", BANNER_AUTO_ROLL, &text);
                }
            },
            Some(Do::Stop) => {
                if !self.tc.back_in_take {
                    // The camera was cut. That is no loss to write into the sound report.
                    self.tc.lost_in_take = false;
                }
                // What went wrong is on the screen already.
                let _ = self.stop_record();
                self.bump_state_rev();
                ended = true;
            }
            None => {}
        }
        self.show_auto_roll();
        ended
    }
}

#[tauri::command]
pub fn set_auto_roll(
    engine: State<'_, SharedEngine>,
    enabled: bool,
) -> Result<FullStateDto, String> {
    let shared: &Arc<Mutex<DesktopEngine>> = &engine.0;
    let mut g = crate::system::stay_alive::lock(shared);
    g.set_auto_roll(enabled);
    Ok(g.state.clone())
}

#[cfg(test)]
#[path = "auto_roll_tests.rs"]
mod tests;
