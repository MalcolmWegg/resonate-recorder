//! The power supply of the computer: on the screen all the time, an alarm when it goes, and the
//! take closed in good order when an empty battery puts the computer to sleep.

use std::ops::ControlFlow;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rr_diagnostics::{query_power_status, PowerSource, PowerStatus};

use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::PowerDto;
use crate::system::stay_alive::{keep_doing, lock};

/// The power supply has gone, or the battery is running out.
pub const BANNER_POWER: &str = "POWER";
/// A take was closed because the battery was empty.
pub const BANNER_POWER_CLOSED: &str = "POWER_CLOSED";

const ASK_EVERY: Duration = Duration::from_secs(2);
const LOW: u8 = 25;
const VERY_LOW: u8 = 10;
/// Going to sleep with no more than this left is taken for an empty battery. Windows does it by
/// itself at 5 %, some makers set it higher.
const EMPTY: u8 = 15;

/// Keep asking the computer how it is powered.
pub fn watch(shared: Arc<Mutex<DesktopEngine>>) {
    #[cfg(windows)]
    sleep_notice::ask_for(Arc::clone(&shared));
    keep_doing("power", shared, |shared| {
        let now = query_power_status();
        lock(shared).power_answered(&now);
        std::thread::sleep(ASK_EVERY);
        ControlFlow::Continue(())
    });
}

/// `None` = no battery (or the system says nothing about one): there is nothing to show.
fn power_dto(s: &PowerStatus) -> Option<PowerDto> {
    let on_battery = s.source == PowerSource::Battery;
    (on_battery || s.battery_percent.is_some()).then_some(PowerDto {
        on_battery,
        percent: s.battery_percent,
        minutes_left: s.estimated_minutes_left.filter(|_| on_battery),
    })
}

/// How loud to say it. The number is on the key in the title bar; a text that changed with every
/// percent would come back every time it is dismissed.
fn alarm(now: Option<&PowerDto>, had_mains: bool) -> Option<(&'static str, &'static str)> {
    let now = now.filter(|p| p.on_battery)?;
    match now.percent {
        Some(p) if p <= VERY_LOW => Some((
            "CRITICAL",
            "BATTERY ALMOST EMPTY — connect the power now, the computer is about to go to sleep",
        )),
        Some(p) if p <= LOW => Some(("CRITICAL", "BATTERY LOW — connect the power")),
        _ if had_mains => Some(("CRITICAL", "POWER SUPPLY GONE — running on the battery")),
        _ => None,
    }
}

impl DesktopEngine {
    pub(crate) fn power_answered(&mut self, status: &PowerStatus) {
        let now = power_dto(status);
        self.had_mains |= status.source == PowerSource::AcOnline;
        match alarm(now.as_ref(), self.had_mains) {
            Some((severity, msg)) => self.push_banner(severity, BANNER_POWER, msg),
            None => self.clear_banner(BANNER_POWER),
        }
        if self.state.power != now {
            self.state.power = now;
            self.bump_state_rev();
        }
    }

    /// The computer is going to sleep. With an empty battery it may not wake up with this take
    /// still open, so the take is closed now. Any other sleep leaves it rolling, as before.
    /// Returns the take to be read back.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn going_to_sleep(&mut self, status: &PowerStatus) -> Option<String> {
        let empty = status.source == PowerSource::Battery
            && status.battery_percent.is_some_and(|p| p <= EMPTY);
        if !empty || !self.is_recording() {
            return None;
        }
        let before = self.state.takes.first().map(|t| t.id.clone());
        // What went wrong is on the screen already.
        let _ = self.stop_record();
        self.bump_state_rev();
        self.push_banner(
            "CRITICAL",
            BANNER_POWER_CLOSED,
            &format!(
                "THE BATTERY WAS EMPTY: the take was closed at {} before the computer went to sleep",
                self.state.timecode
            ),
        );
        let newest = self.state.takes.first().map(|t| t.id.clone());
        newest.filter(|id| Some(id) != before.as_ref())
    }
}

#[cfg(windows)]
mod sleep_notice {
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use windows_sys::Win32::System::Power::{
        PowerRegisterSuspendResumeNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_APMSUSPEND};

    use crate::cart::engine_bridge::DesktopEngine;

    type Shared = Mutex<DesktopEngine>;

    /// Windows calls this before it sleeps, and waits about two seconds.
    unsafe extern "system" fn told(context: *const c_void, kind: u32, _: *const c_void) -> u32 {
        if kind == PBT_APMSUSPEND {
            // SAFETY: `ask_for` gave one reference away for the life of the program.
            let engine = unsafe {
                Arc::increment_strong_count(context.cast::<Shared>());
                Arc::from_raw(context.cast::<Shared>())
            };
            // A fault must not get back into Windows: that would end the program.
            let _ = crate::system::stay_alive::caught(|| close_take(&engine));
        }
        0
    }

    fn close_take(engine: &Arc<Shared>) {
        let status = rr_diagnostics::query_power_status();
        let closed = crate::system::stay_alive::lock(engine).going_to_sleep(&status);
        if let Some(id) = closed {
            crate::takes::persistence_bridge::finish_saving(Duration::from_secs(1));
            crate::takes::take_verify::spawn_take_verification(Arc::clone(engine), id);
        }
    }

    pub fn ask_for(engine: Arc<Shared>) {
        let wanted = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(told),
            Context: Arc::into_raw(engine).cast_mut().cast(),
        };
        let mut handle = std::ptr::null_mut();
        // SAFETY: Windows copies `wanted`; the engine behind it is never freed.
        let error = unsafe {
            PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                std::ptr::from_ref(&wanted).cast_mut().cast(),
                &mut handle,
            )
        };
        if error != 0 {
            crate::system::error_log::note(&format!(
                "Windows will not say when it goes to sleep ({error})"
            ));
        }
    }
}

#[cfg(test)]
#[path = "power_watch_tests.rs"]
mod tests;
