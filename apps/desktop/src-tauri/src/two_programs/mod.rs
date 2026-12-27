//! The recorder and its windows as two programs. The one the user starts is the recorder: it
//! holds the sound, the files, the timecode and the settings. It starts the windows as a second
//! program and talks to it through two pipes. If the windows crash or hang, the take does not
//! notice, and new windows come. If the recorder crashes, the windows start it again.
//!
//! Off unless it is turned on (`AppSettings::separate_recorder`, or `RR_TWO_PROGRAMS=1`).

use serde::Serialize;

use crate::app_settings;
use crate::roll_again::Crash;

mod outbox;
mod pipes;
pub mod recorder;
pub mod window;
mod wire;

/// Starts this program as the windows of a recorder.
const WINDOW_FLAG: &str = "--window";
/// Starts the recorder again after a crash. Behind it: how many times in a row, who had begun
/// the take that rolled, and when it crashed.
const AGAIN_FLAG: &str = "--after-crash";
/// Tells the windows how often the recorder has crashed lately.
const AGAIN_ENV: &str = "RR_AFTER_CRASH";

pub fn is_the_window() -> bool {
    std::env::args().nth(1).as_deref() == Some(WINDOW_FLAG)
}

/// How it came to this start. `None` = the user started it.
fn after_crash() -> Option<Crash> {
    read_crash(std::env::args().skip(1))
}

fn read_crash(mut args: impl Iterator<Item = String>) -> Option<Crash> {
    if args.next().as_deref() != Some(AGAIN_FLAG) {
        return None;
    }
    let count = args.next().and_then(|n| n.parse().ok()).unwrap_or(1);
    let rolled = args.next().and_then(|w| serde_json::from_str(&w).ok());
    let at = args.next().and_then(|n| n.parse().ok());
    Some(Crash {
        count,
        rolled: rolled.unwrap_or_default(),
        at: at.unwrap_or(0),
    })
}

/// The arguments that `read_crash` reads.
fn tell_crash(crash: Crash) -> Vec<String> {
    let who = serde_json::to_string(&crash.rolled).unwrap_or_default();
    vec![
        AGAIN_FLAG.into(),
        crash.count.to_string(),
        who,
        crash.at.to_string(),
    ]
}

/// From this start on, that is: the switch works from the next one on.
pub fn wanted() -> bool {
    match std::env::var("RR_TWO_PROGRAMS").as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => app_settings::load().separate_recorder,
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TwoPrograms {
    /// It runs that way now.
    pub running: bool,
    /// It will after the next start.
    pub wanted: bool,
}

#[tauri::command(async)]
pub fn get_two_programs() -> TwoPrograms {
    TwoPrograms {
        running: recorder::is_running(),
        wanted: app_settings::load().separate_recorder,
    }
}

#[tauri::command(async)]
pub fn set_two_programs(enabled: bool) -> Result<TwoPrograms, String> {
    app_settings::update(|s| s.separate_recorder = enabled)?;
    Ok(get_two_programs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roll_again::Rolls;

    #[test]
    fn the_next_recorder_learns_how_the_last_one_ended() {
        for rolled in [Rolls::No, Rolls::ByHand, Rolls::ByCamera] {
            let crash = Crash {
                count: 2,
                rolled,
                at: 1_766_800_000_123,
            };
            assert_eq!(read_crash(tell_crash(crash).into_iter()), Some(crash));
        }
        assert_eq!(read_crash(std::iter::empty()), None);
        let old = [AGAIN_FLAG.to_owned(), "4".to_owned()];
        assert_eq!(
            read_crash(old.into_iter()).map(|c| c.rolled),
            Some(Rolls::No)
        );
    }
}
