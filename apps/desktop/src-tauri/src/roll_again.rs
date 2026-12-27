//! The recorder crashed in the middle of a take, and its window has started it again
//! (`two_programs`): it goes on recording by itself, in a new take of the same scene. A few
//! seconds are lost instead of everything until somebody looks at the screen.
//!
//! A take begun by the camera only goes on if the camera's timecode still runs (`auto_roll`).

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::engine_bridge::{DesktopEngine, BANNER_PREROLL_SHORT};
use crate::take_journal::{join_notes, CUT_OFF};

pub const BANNER_RECORDER_BACK: &str = "RECORDER_BACK";
/// So many crashes in a row: recording itself may be what makes it crash.
const ENOUGH: u32 = 3;
/// An interface that comes back later than this must not start a take by surprise.
const PATIENCE: Duration = Duration::from_secs(120);
const TRY_AGAIN: Duration = Duration::from_millis(500);
/// Timecode from an input needs a moment to be read. The sound until then is in the take.
const TIMECODE: Duration = Duration::from_secs(2);
/// Nothing from the camera for so long: it was cut meanwhile. Its next start is another take.
const CAMERA: Duration = Duration::from_secs(3);

/// Who began the take that rolls now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Rolls {
    #[default]
    No,
    ByHand,
    ByCamera,
}

/// What the window knows about a recorder that crashed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crash {
    /// Crashes in a row.
    pub count: u32,
    pub rolled: Rolls,
    /// When, in ms since 1970. 0 = not known.
    pub at: u64,
}

pub fn now_ms() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(0))
}

/// A take that is still to be started.
pub struct RollAgain {
    crash: Crash,
    until: Instant,
    /// The interface has been open since.
    open: Option<Instant>,
    tried: Option<Instant>,
}

impl DesktopEngine {
    /// For the window, which has to know it if this program is suddenly gone.
    pub(crate) fn who_rolls(&self) -> Rolls {
        match &self.roll_again {
            Some(r) => r.crash.rolled,
            None if !self.is_recording() => Rolls::No,
            None if self.auto_roll.ends_the_take() => Rolls::ByCamera,
            None => Rolls::ByHand,
        }
    }

    pub(crate) fn back_after_crash(&mut self, crash: Crash) {
        let (text, go_on) = match crash.rolled {
            Rolls::No => ("THE RECORDER HAD TO START AGAIN. No take was rolling. Check the inputs", false),
            _ if crash.count > ENOUGH => ("THE RECORDER KEEPS CRASHING IN TAKES. It does not roll again by itself any more. Check the interface, then press REC", false),
            Rolls::ByHand => ("THE RECORDER CRASHED IN A TAKE. A new take starts by itself as soon as the interface is open", true),
            Rolls::ByCamera => ("THE RECORDER CRASHED IN A TAKE. A new take starts by itself if the camera's timecode still runs", true),
        };
        self.push_banner("CRITICAL", BANNER_RECORDER_BACK, text);
        if !go_on {
            return;
        }
        // The next one is of the same kind. Scene and take number came with the repair.
        let last = self.state.takes.first();
        self.state.wild_armed |= last.is_some_and(|t| t.wild_track && t.notes.contains(CUT_OFF));
        if crash.rolled == Rolls::ByCamera {
            self.auto_roll.carry_on();
        }
        self.roll_again = Some(RollAgain {
            crash,
            until: Instant::now() + PATIENCE,
            open: None,
            tried: None,
        });
    }

    /// Somebody pressed STOP before it came to that.
    pub(crate) fn do_not_roll_again(&mut self) {
        if self.roll_again.take().is_some() {
            self.auto_roll.begun_by_hand();
            let text =
                "THE RECORDER CRASHED IN A TAKE. No new take was started, because STOP was pressed";
            self.push_banner("CRITICAL", BANNER_RECORDER_BACK, text);
        }
    }

    /// Looked at all the time. Does nothing unless a take is owed.
    pub(crate) fn roll_again_if_owed(&mut self, now: Instant) {
        let ready = self.allow_offline_record
            || self.audio.live_active && !self.audio.opening && self.audio.frames_captured() > 0;
        let waits_for_tc = self.ltc_input_channel().is_some() && !self.state.tc_locked;
        let recording = self.is_recording();
        let camera_runs = self.auto_roll.hears_timecode();
        let Some(r) = &mut self.roll_again else {
            return;
        };
        if recording {
            self.roll_again = None;
            let text =
                "THE RECORDER CRASHED IN A TAKE. The take that rolls now was started by hand";
            self.push_banner("CRITICAL", BANNER_RECORDER_BACK, text);
            return;
        }
        if now >= r.until {
            self.roll_again = None;
            self.auto_roll.begun_by_hand();
            let text = "THE RECORDER CRASHED IN A TAKE AND NOTHING IS RECORDING NOW. Check the interface and press REC";
            self.push_banner("CRITICAL", BANNER_RECORDER_BACK, text);
            self.bump_state_rev();
            return;
        }
        if !ready {
            r.open = None;
            return;
        }
        let open = now.saturating_duration_since(*r.open.get_or_insert(now));
        if r.crash.rolled == Rolls::ByCamera && open >= CAMERA && !camera_runs {
            self.roll_again = None;
            let text = "THE RECORDER CRASHED IN A TAKE. The camera has stopped since, so no new take was started. AUTO-ROLL waits for its next start";
            self.push_banner("CRITICAL", BANNER_RECORDER_BACK, text);
            self.bump_state_rev();
            return;
        }
        let too_soon = r.tried.is_some_and(|t| now < t + TRY_AGAIN);
        if r.crash.rolled != Rolls::ByHand || too_soon || waits_for_tc && open < TIMECODE {
            return;
        }
        r.tried = Some(now);
        self.auto_roll.begun_by_hand();
        // From the first sound the interface has given.
        if let Err(why) = self.start_after_crash(0) {
            let text = format!(
                "THE RECORDER CRASHED IN A TAKE AND COULD NOT ROLL AGAIN: {why}. Trying again"
            );
            self.push_banner("CRITICAL", BANNER_RECORDER_BACK, &text);
        }
        self.bump_state_rev();
    }

    /// Start a take, from a capture frame that is past. If it takes the place of one that a
    /// crash cut off, it says so.
    pub(crate) fn start_after_crash(&mut self, from: u64) -> Result<(), String> {
        let Some(crash) = self.roll_again.as_ref().map(|r| r.crash) else {
            return self.start_record_from(Some(from)).map(|_| ());
        };
        let rate = u64::from(self.audio.active_sample_rate.max(1));
        let heard = self.audio.live_dsp.abs_frames().saturating_sub(from) * 1_000 / rate;
        let missing = missing_secs(crash.at, now_ms(), heard);
        let gap = missing.map_or(String::new(), |s| format!(", about {s} s missing"));
        let notes = self.state.notes.clone();
        self.state.notes = join_notes(&notes, &format!("GOES ON AFTER A RECORDER CRASH{gap}"));
        if let Err(e) = self.start_record_from(Some(from)) {
            self.state.notes = notes;
            return Err(e);
        }
        self.roll_again = None;
        // There can be no sound from before the interface was open.
        self.clear_banner(BANNER_PREROLL_SHORT);
        let (scene, take) = (self.state.scene.clone(), self.state.take);
        self.push_banner(
            "CRITICAL",
            BANNER_RECORDER_BACK,
            &format!("THE RECORDER CRASHED AND ROLLED AGAIN BY ITSELF{gap}. Now recording scene {scene} take {take}. Check the inputs"),
        );
        Ok(())
    }
}

/// Between the crash and the first sound of the new take. `None` = the clock was set meanwhile.
fn missing_secs(crash: u64, now: u64, heard: u64) -> Option<u64> {
    let ms = now.checked_sub(heard)?.checked_sub(crash)?;
    (crash > 0 && ms < 600_000).then(|| ms.div_ceil(1_000).max(1))
}

#[cfg(test)]
#[path = "roll_again_tests.rs"]
mod tests;
