//! Windows: locks the pages this program really uses, as `mlockall` does on Linux.
//!
//! A minimum for the working set is not enough, although Windows agrees to a hard one: after
//! four hours of a take it had taken 78 of 211 MB down to that, with a minimum of 507 MB. While
//! its drive was busy, the recorder then waited seconds for its own memory. Locked pages stay.
//!
//! Only what is in the memory now is locked: nothing is fetched from a drive for it, and what
//! was reserved but never used costs nothing. What comes into use later is found by the next look.

use std::time::Duration;

use windows_sys::Win32::Foundation::{GetLastError, ERROR_WORKING_SET_QUOTA};
use windows_sys::Win32::System::Memory::{
    VirtualLock, VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_GUARD, PAGE_NOACCESS,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const PAGE: usize = 4096;
/// Pages looked at in one go.
const AT_ONCE: usize = 4096;
/// In `VirtualAttributes`: the page is in the memory; it is locked.
const THERE: usize = 1;
const LOCKED: usize = 1 << 22;
/// Looks right after the start, when the program still grows, and later.
const SOON: Duration = Duration::from_secs(2);
const LATER: Duration = Duration::from_secs(10);
const SOON_LOOKS: u32 = 60;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    /// Pages that are locked now.
    pub locked: usize,
    /// Windows gives no more.
    pub full: bool,
}

/// Lock everything that is in use, but not more than `most` bytes.
pub fn lock(most: usize) -> Look {
    let mut look = Look::default();
    let mut seen = vec![PSAPI_WORKING_SET_EX_INFORMATION::default_at(0); AT_ONCE];
    let mut at = 0_usize;
    loop {
        // SAFETY: all zero is a valid value, and the size is right.
        let region = unsafe {
            let mut m: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            let size = std::mem::size_of::<MEMORY_BASIC_INFORMATION>();
            if VirtualQuery(at as *const _, &mut m, size) == 0 {
                return look;
            }
            m
        };
        let (from, size) = (region.BaseAddress as usize, region.RegionSize);
        at = from + size.max(PAGE);
        if region.State != MEM_COMMIT || region.Protect & (PAGE_GUARD | PAGE_NOACCESS) != 0 {
            continue;
        }
        for start in (from..from + size).step_by(AT_ONCE * PAGE) {
            let n = ((from + size - start) / PAGE).min(AT_ONCE);
            lock_some(start, &mut seen[..n], most, &mut look);
            if look.full {
                return look;
            }
        }
    }
}

fn lock_some(
    start: usize,
    pages: &mut [PSAPI_WORKING_SET_EX_INFORMATION],
    most: usize,
    look: &mut Look,
) {
    for (i, p) in pages.iter_mut().enumerate() {
        *p = PSAPI_WORKING_SET_EX_INFORMATION::default_at(start + i * PAGE);
    }
    // SAFETY: Windows writes only into `pages`, whose size it gets.
    let known = unsafe {
        let size = std::mem::size_of_val(pages) as u32;
        K32QueryWorkingSetEx(GetCurrentProcess(), pages.as_mut_ptr().cast(), size) != 0
    };
    if !known {
        return;
    }
    // SAFETY: a union of a number and its bits.
    let state = |p: &PSAPI_WORKING_SET_EX_INFORMATION| unsafe {
        p.VirtualAttributes.Flags & (THERE | LOCKED)
    };
    let mut i = 0;
    for run in pages.chunk_by(|a, b| state(a) == state(b)) {
        let from = start + i * PAGE;
        i += run.len();
        match state(&run[0]) {
            THERE => {}
            s if s & THERE != 0 => {
                look.locked += run.len();
                continue;
            }
            _ => continue,
        }
        if (look.locked + run.len()) * PAGE > most {
            look.full = true;
            return;
        }
        // SAFETY: changes nothing but where our own memory may be. Memory that was given back
        // in the meantime is an error, not a fault.
        unsafe {
            if VirtualLock(from as *const _, run.len() * PAGE) != 0 {
                look.locked += run.len();
            } else if GetLastError() == ERROR_WORKING_SET_QUOTA {
                look.full = true;
                return;
            }
        }
    }
}

/// Look again and again, for as long as the program runs.
pub fn keep_locked(most: usize) {
    let work = move || {
        for looks in 0_u32.. {
            std::thread::sleep(if looks < SOON_LOOKS { SOON } else { LATER });
            lock(most);
        }
    };
    let started = std::thread::Builder::new()
        .name("hold-memory".into())
        .spawn(work);
    if let Err(e) = started {
        super::error_log::note_error("memory: it is locked only once", e);
    }
}

trait At {
    fn default_at(address: usize) -> Self;
}

impl At for PSAPI_WORKING_SET_EX_INFORMATION {
    fn default_at(address: usize) -> Self {
        // SAFETY: numbers and an address that is only looked up.
        let mut p: Self = unsafe { std::mem::zeroed() };
        p.VirtualAddress = address as *mut _;
        p
    }
}
