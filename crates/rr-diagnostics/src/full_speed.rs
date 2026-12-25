//! Runs the recorder ahead of other programs for as long as it is open: high priority, never
//! slowed down to save power, and Windows set to "Best performance". Does nothing elsewhere.
//!
//! The power mode is a setting of the computer, so the operator's own one is noted in a file
//! and put back at the end; after a crash, at the end of the next session.

use std::path::Path;

/// What Windows agreed to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FullSpeed {
    pub high_priority: bool,
    pub never_throttled: bool,
    pub best_performance: bool,
}

/// Call once at the start. `note` is where the operator's power mode is remembered.
pub fn full_speed(note: &Path) -> FullSpeed {
    #[cfg(windows)]
    {
        let (high_priority, never_throttled) = windows_speed::raise_process();
        FullSpeed {
            high_priority,
            never_throttled,
            best_performance: windows_speed::best_performance(note),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = note;
        FullSpeed::default()
    }
}

/// Only the first two, for a process that helps the program: they end with it.
pub fn keep_this_process_fast() {
    #[cfg(windows)]
    windows_speed::raise_process();
}

/// Call when the program ends.
pub fn normal_speed(note: &Path) {
    #[cfg(windows)]
    windows_speed::put_back(note);
    #[cfg(not(windows))]
    let _ = note;
}

#[cfg(any(windows, test))]
fn parse(text: &str) -> Option<u128> {
    u128::from_str_radix(text.trim(), 16).ok()
}

#[cfg(windows)]
mod windows_speed {
    use std::path::Path;

    const HIGH_PRIORITY_CLASS: u32 = 0x80;
    const PROCESS_POWER_THROTTLING: i32 = 4;
    /// Processor speed (1) and timer precision (4).
    const SPEED_AND_TIMER: u32 = 5;
    /// "Best performance", ded574b5-45a0-4f42-8737-46345c09c238, as Windows keeps it in memory.
    const BEST: [u8; 16] = [
        0xb5, 0x74, 0xd5, 0xde, 0xa0, 0x45, 0x42, 0x4f, 0x87, 0x37, 0x46, 0x34, 0x5c, 0x09, 0xc2,
        0x38,
    ];

    #[repr(C)]
    struct Throttling {
        version: u32,
        control: u32,
        state: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn SetPriorityClass(process: isize, class: u32) -> i32;
        fn SetProcessInformation(
            process: isize,
            class: i32,
            info: *const Throttling,
            n: u32,
        ) -> i32;
        fn LoadLibraryA(name: *const u8) -> isize;
        fn GetProcAddress(module: isize, name: *const u8) -> *const core::ffi::c_void;
    }

    type GetMode = unsafe extern "system" fn(*mut [u8; 16]) -> u32;
    /// A GUID "by value" is handed over as its address.
    type SetMode = unsafe extern "system" fn(*const [u8; 16]) -> u32;

    pub fn raise_process() -> (bool, bool) {
        let info = Throttling {
            version: 1,
            control: SPEED_AND_TIMER,
            state: 0,
        };
        let size = std::mem::size_of::<Throttling>() as u32;
        // SAFETY: the pseudo-handle is always valid; `info` outlives the call and `size` is its.
        unsafe {
            let me = GetCurrentProcess();
            (
                SetPriorityClass(me, HIGH_PRIORITY_CLASS) != 0,
                SetProcessInformation(me, PROCESS_POWER_THROTTLING, &info, size) != 0,
            )
        }
    }

    /// Not in every Windows, so they are looked up.
    fn power_mode() -> Option<(GetMode, SetMode)> {
        // SAFETY: both names end in a zero; the signatures are those of powrprof.dll on 64 bit.
        unsafe {
            let dll = LoadLibraryA(c"powrprof.dll".as_ptr().cast());
            if dll == 0 {
                return None;
            }
            let get = GetProcAddress(dll, c"PowerGetActualOverlayScheme".as_ptr().cast());
            let set = GetProcAddress(dll, c"PowerSetActiveOverlayScheme".as_ptr().cast());
            if get.is_null() || set.is_null() {
                return None;
            }
            Some((
                std::mem::transmute::<*const core::ffi::c_void, GetMode>(get),
                std::mem::transmute::<*const core::ffi::c_void, SetMode>(set),
            ))
        }
    }

    pub fn best_performance(note: &Path) -> bool {
        let Some((get, set)) = power_mode() else {
            return false;
        };
        let mut now = [0u8; 16];
        // SAFETY: `now` has room for one GUID.
        if unsafe { get(&mut now) } != 0 {
            return false;
        }
        if now == BEST {
            return true;
        }
        let text = format!("{:032x}", u128::from_be_bytes(now));
        // Never change what could not be put back.
        if !note.exists() && std::fs::write(note, text).is_err() {
            return false;
        }
        // SAFETY: a valid GUID.
        unsafe { set(&BEST) == 0 }
    }

    pub fn put_back(note: &Path) {
        let Ok(text) = std::fs::read_to_string(note) else {
            return;
        };
        if let (Some(old), Some((_, set))) = (super::parse(&text), power_mode()) {
            // SAFETY: a GUID that Windows gave us.
            unsafe {
                set(&old.to_be_bytes());
            }
        }
        let _ = std::fs::remove_file(note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_noted_power_mode_reads_back() {
        let mode = [
            0u8, 0x74, 0xd5, 0xde, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0xff,
        ];
        let n = u128::from_be_bytes(mode);
        assert_eq!(
            parse(&format!("{n:032x}\n")).map(u128::to_be_bytes),
            Some(mode)
        );
        assert_eq!(parse("not a mode"), None);
    }
}
