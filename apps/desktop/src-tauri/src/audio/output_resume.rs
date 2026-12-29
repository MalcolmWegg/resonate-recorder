//! LTC OUT comes back by itself after a restart (decision Q108): cameras and slates downstream
//! must not lose timecode because the recorder restarted. Sound does not: headphones, mix and
//! IFB stay OFF until the operator clicks HW OUT, so nothing starts playing on set unasked.

use std::ops::ControlFlow;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::audio::audio_output::{turn_on, Carry};
use crate::cart::engine_bridge::DesktopEngine;
use crate::system::stay_alive::{keep_doing, lock};

pub const BANNER_LTC_OUT: &str = "LTC_OUT";
/// The input opens first; an interface that is slow to appear does not hold up timecode longer.
const INPUT_FIRST: Duration = Duration::from_secs(10);
const LOOK_EVERY: Duration = Duration::from_millis(500);
const TRY_EVERY: Duration = Duration::from_secs(3);

enum Next {
    Done,
    Wait,
    Open(Option<String>),
}

impl DesktopEngine {
    /// LTC OUT was switched off: there is nothing left to bring back or keep open.
    pub(crate) fn stop_resumed_ltc(&mut self) {
        if self.audio_out.ltc_waiting || self.audio_out.snapshot().ltc_only {
            self.audio_out.turn_off();
            self.clear_banner(BANNER_LTC_OUT);
        }
    }

    fn next_for_ltc(&mut self, input_expected: bool, waited: Duration) -> Next {
        if !self.audio_out.ltc_waiting {
            return Next::Done;
        }
        let input_coming = input_expected && !self.audio.live_active && waited < INPUT_FIRST;
        // Opening a device can disturb the one that records. That can wait for the cut.
        if self.audio.opening || input_coming || self.is_recording() {
            return Next::Wait;
        }
        if self.tc.waiting_for_ltc() {
            self.push_banner(
                "WARNING",
                BANNER_LTC_OUT,
                "LTC OUT is waiting: it carried timecode from LTC IN, which has to be jammed again first",
            );
            return Next::Wait;
        }
        Next::Open(self.audio_out.snapshot().selected_device_id)
    }
}

/// Keep trying until timecode goes out again or the operator chooses something else.
pub fn resume_ltc(shared: Arc<Mutex<DesktopEngine>>, input_expected: bool) {
    if !lock(&shared).audio_out.ltc_waiting {
        return;
    }
    let started = Instant::now();
    keep_doing("ltc-again", shared, move |shared| {
        std::thread::sleep(LOOK_EVERY);
        let next = lock(shared).next_for_ltc(input_expected, started.elapsed());
        let device = match next {
            Next::Done => return ControlFlow::Break(()),
            Next::Wait => return ControlFlow::Continue(()),
            Next::Open(d) => d,
        };
        let opened = turn_on(shared, device.as_deref(), Carry::LtcOnly);
        let mut g = lock(shared);
        g.bump_state_rev();
        match opened {
            Ok(_) => {
                g.clear_banner(BANNER_LTC_OUT);
                return ControlFlow::Break(());
            }
            Err(e) => {
                g.push_banner(
                    "WARNING",
                    BANNER_LTC_OUT,
                    &format!(
                        "NO LTC OUT: it was on before the restart, but {e}. Trying again every 3 s"
                    ),
                );
            }
        }
        drop(g);
        std::thread::sleep(TRY_EVERY);
        ControlFlow::Continue(())
    });
}

#[cfg(test)]
#[path = "output_resume_tests.rs"]
mod tests;
