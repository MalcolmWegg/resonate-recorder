//! The part that runs as administrator: measures, writes the answer, ends.

use std::time::{Duration, Instant};

use rr_diagnostics::{DriverReport, LoadedDrivers};
use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_INVALID_PARAMETER, HANDLE, LUID, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_DEBUG_NAME,
    SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32EnumDeviceDrivers, K32GetDeviceDriverBaseNameW,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, WaitForSingleObject, PROCESS_SYNCHRONIZE,
};

use super::exchange::{Exchange, Order};
use super::kernel_trace::{stop_session, KernelTrace};

/// On top of the measurement. Then it ends, whatever hangs.
const HARD_LIMIT: Duration = Duration::from_secs(12);
const LOOK_EVERY: Duration = Duration::from_millis(100);

pub fn run(order: &Order) {
    let Some(exchange) = Exchange::open(&order.folder) else {
        return;
    };
    let longest = Duration::from_secs(u64::from(order.secs)) + HARD_LIMIT;
    std::thread::spawn(move || {
        std::thread::sleep(longest);
        stop_session();
        std::process::exit(1);
    });
    // Without a readable answer the app says that there is no result.
    let _ = exchange.answer(measure(order, &exchange));
}

fn measure(order: &Order, exchange: &Exchange) -> Result<DriverReport, String> {
    let app = App::find(order.app);
    // A take may have started while Windows asked for permission.
    if exchange.should_stop() || app.is_gone() {
        return Err("Stopped before anything was measured".to_owned());
    }
    // Before the list of drivers: from Windows 11 24H2 on the driver addresses are all zero without it.
    allow_debug();
    let mut drivers = LoadedDrivers::default();
    add_loaded(&mut drivers);
    if drivers.is_empty() {
        return Err("Windows did not say which drivers are loaded".to_owned());
    }
    if exchange.should_stop() || app.is_gone() {
        return Err("Stopped before anything was measured".to_owned());
    }
    let trace = KernelTrace::start()?;
    let begun = Instant::now();
    let length = Duration::from_secs(u64::from(order.secs));
    while begun.elapsed() < length
        && !trace.has_ended()
        && !exchange.should_stop()
        && !app.is_gone()
    {
        std::thread::sleep(LOOK_EVERY);
    }
    let secs = begun.elapsed().as_secs_f32().round() as u32;
    let (tally, lost) = trace.finish()?;
    // Again, for drivers that were loaded meanwhile.
    add_loaded(&mut drivers);
    let report = tally.report(&drivers, secs, lost);
    if report.events == 0 {
        // Every computer has some within a second: silence is no good news.
        return Err("Windows did not hand over any measurements".to_owned());
    }
    Ok(report)
}

/// The program that wants the answer.
enum App {
    ByHand,
    Gone,
    Running(HANDLE),
}

impl App {
    fn find(id: u32) -> Self {
        if id == 0 {
            return Self::ByHand;
        }
        // SAFETY: no pointers; the handle is closed in `drop`.
        unsafe {
            let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
            if !handle.is_null() {
                Self::Running(handle)
            } else if GetLastError() == ERROR_INVALID_PARAMETER {
                Self::Gone
            } else {
                // Not allowed to look: the time limit has to do.
                Self::ByHand
            }
        }
    }

    fn is_gone(&self) -> bool {
        match self {
            Self::ByHand => false,
            Self::Gone => true,
            // SAFETY: the handle is ours until `drop`.
            Self::Running(h) => unsafe { WaitForSingleObject(*h, 0) == WAIT_OBJECT_0 },
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if let Self::Running(h) = self {
            // SAFETY: ours, and closed once.
            unsafe { CloseHandle(*h) };
        }
    }
}

/// An administrator has this right, but it is switched off at first.
fn allow_debug() {
    // SAFETY: every pointer is to a local of the right type; the token is closed.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token) == 0 {
            return;
        }
        let mut id = LUID {
            LowPart: 0,
            HighPart: 0,
        };
        let name: PCWSTR = SE_DEBUG_NAME;
        if LookupPrivilegeValueW(std::ptr::null(), name, &mut id) != 0 {
            let on = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: id,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            AdjustTokenPrivileges(token, 0, &on, 0, std::ptr::null_mut(), std::ptr::null_mut());
        }
        CloseHandle(token);
    }
}

fn add_loaded(drivers: &mut LoadedDrivers) {
    let mut bases = vec![std::ptr::null_mut::<core::ffi::c_void>(); 4096];
    let size = std::mem::size_of_val(bases.as_slice()) as u32;
    let mut needed = 0u32;
    // SAFETY: the list has room for `size` bytes.
    if unsafe { K32EnumDeviceDrivers(bases.as_mut_ptr(), size, &mut needed) } == 0 {
        return;
    }
    bases.truncate(needed as usize / std::mem::size_of::<*mut core::ffi::c_void>());
    for base in bases {
        let mut name = [0u16; 260];
        // SAFETY: the text has room for as many characters as it says.
        let n = unsafe { K32GetDeviceDriverBaseNameW(base, name.as_mut_ptr(), name.len() as u32) };
        if let Some(name) = name.get(..n as usize).filter(|n| !n.is_empty()) {
            drivers.add(base as u64, String::from_utf16_lossy(name));
        }
    }
}
