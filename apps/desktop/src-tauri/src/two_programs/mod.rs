//! The recorder and its windows as two programs. The one the user starts is the recorder: it
//! holds the sound, the files, the timecode and the settings. It starts the windows as a second
//! program and talks to it through two pipes. If the windows crash or hang, the take does not
//! notice, and new windows come. If the recorder crashes, the windows start it again.
//!
//! Off unless it is turned on (`AppSettings::separate_recorder`, or `RR_TWO_PROGRAMS=1`).

use serde::Serialize;

use crate::app_settings;

mod outbox;
mod pipes;
pub mod recorder;
pub mod window;
mod wire;

/// Starts this program as the windows of a recorder.
const WINDOW_FLAG: &str = "--window";
/// Starts the recorder again after a crash. The next argument says how many times in a row.
const AGAIN_FLAG: &str = "--after-crash";
/// Tells the windows how often the recorder has crashed lately.
const AGAIN_ENV: &str = "RR_AFTER_CRASH";

pub fn is_the_window() -> bool {
    std::env::args().nth(1).as_deref() == Some(WINDOW_FLAG)
}

/// How many crashes in a row led to this start. 0 = the user started it.
fn crashes_before() -> u32 {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(AGAIN_FLAG) {
        return 0;
    }
    args.next().and_then(|n| n.parse().ok()).unwrap_or(1)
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
