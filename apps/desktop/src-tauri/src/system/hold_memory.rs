//! Keeps the recorder's memory out of the swap file. If the computer moves a part of it to the
//! disk and that part is needed again, the sound waits for the disk.

use std::sync::OnceLock;

/// What the system agreed to, and in which way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    Yes(&'static str),
    /// This computer moves nothing to a disk.
    NotNeeded,
    No,
    /// Nobody asked, or there is no way to ask here.
    Unknown,
}

static HELD: OnceLock<Held> = OnceLock::new();

/// Call once at the start of the program that records.
pub fn hold() -> &'static Held {
    HELD.get_or_init(|| system::hold(false))
}

/// The same for the small process that runs an ASIO driver.
#[cfg(all(windows, feature = "asio"))]
pub fn hold_for_a_driver() -> &'static Held {
    HELD.get_or_init(|| system::hold(true))
}

pub fn held() -> &'static Held {
    HELD.get().unwrap_or(&Held::Unknown)
}

/// Memory programs could still get, in MB.
pub fn free_mb() -> Option<u64> {
    system::free_mb()
}

#[cfg(target_os = "linux")]
mod system {
    use super::Held;

    pub fn hold(_small: bool) -> Held {
        if may_hold_everything() {
            // Only what is really used, also later. Without `ONFAULT` every thread would take
            // its whole stack at once.
            let all = libc::MCL_CURRENT | libc::MCL_FUTURE | libc::MCL_ONFAULT;
            // SAFETY: changes nothing but where our own memory may be.
            if unsafe { libc::mlockall(all) } == 0 {
                return Held::Yes("all of it is locked");
            }
        }
        if own_group().is_some_and(|dir| std::fs::write(dir + "/memory.swap.max", "0").is_ok()) {
            return Held::Yes("the system leaves this program out of the swap file");
        }
        match std::fs::read_to_string("/proc/swaps") {
            Ok(list) if list.lines().count() < 2 => Held::NotNeeded,
            _ => Held::No,
        }
    }

    /// With a limit the program would end as soon as it needs more than that.
    fn may_hold_everything() -> bool {
        // SAFETY: the calls only read and write `limit`.
        unsafe {
            let mut limit: libc::rlimit = std::mem::zeroed();
            if libc::getrlimit(libc::RLIMIT_MEMLOCK, &mut limit) != 0 {
                return false;
            }
            limit.rlim_cur = limit.rlim_max;
            let all = limit.rlim_max == libc::RLIM_INFINITY;
            all && libc::setrlimit(libc::RLIMIT_MEMLOCK, &limit) == 0
        }
    }

    /// The group of processes that is only this program, as desktops start it.
    fn own_group() -> Option<String> {
        group_of_one_app(&std::fs::read_to_string("/proc/self/cgroup").ok()?)
    }

    pub(super) fn group_of_one_app(list: &str) -> Option<String> {
        let path = list.lines().find_map(|l| l.strip_prefix("0::"))?;
        let name = path.rsplit('/').next()?;
        // In a terminal the shell and its other programs would be in it as well.
        let one_app = name.starts_with("app-") && name.ends_with(".scope");
        let terminal = name.to_ascii_lowercase().contains("term") || name.contains("onsole");
        (one_app && !terminal).then(|| format!("/sys/fs/cgroup{path}"))
    }

    pub fn free_mb() -> Option<u64> {
        let all = std::fs::read_to_string("/proc/meminfo").ok()?;
        let line = all.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?;
        let kb: u64 = line.trim().trim_end_matches("kB").trim().parse().ok()?;
        Some(kb / 1024)
    }
}

#[cfg(windows)]
mod system {
    use super::Held;
    use crate::system::used_pages;
    use windows_sys::Win32::System::Memory::SetProcessWorkingSetSizeEx;
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetPerformanceInfo, PERFORMANCE_INFORMATION,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    const MB: usize = 1024 * 1024;
    const MINIMUM_IS_HARD: u32 = 1;
    const MAXIMUM_IS_SOFT: u32 = 8;

    fn memory() -> Option<PERFORMANCE_INFORMATION> {
        let size = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
        // SAFETY: all zero is a valid value, and `size` is its size.
        unsafe {
            let mut info: PERFORMANCE_INFORMATION = std::mem::zeroed();
            (K32GetPerformanceInfo(&mut info, size) != 0).then_some(info)
        }
    }

    /// Not more than the minimum can be locked. The minimum alone does not hold anything
    /// ([`used_pages`]).
    pub fn hold(small: bool) -> Held {
        let all = memory().map_or(0, |m| m.PhysicalTotal * m.PageSize);
        let most = if small {
            128 * MB
        } else {
            (all / 8).clamp(128 * MB, 768 * MB)
        };
        for part in [1, 2, 4] {
            let least = most / part;
            let how = MINIMUM_IS_HARD | MAXIMUM_IS_SOFT;
            // SAFETY: the pseudo-handle is always valid.
            let done = unsafe {
                SetProcessWorkingSetSizeEx(GetCurrentProcess(), least, 4 * most, how) != 0
            };
            if done {
                let most = least - least / 8;
                if used_pages::lock(most).locked == 0 {
                    return Held::No;
                }
                used_pages::keep_locked(most);
                return Held::Yes("what it uses is locked");
            }
        }
        Held::No
    }

    pub fn free_mb() -> Option<u64> {
        memory().map(|m| (m.PhysicalAvailable * m.PageSize / MB) as u64)
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod system {
    pub fn hold(_small: bool) -> super::Held {
        super::Held::Unknown
    }
    pub fn free_mb() -> Option<u64> {
        None
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn only_a_group_of_its_own_is_changed() {
        let of = |name: &str| {
            let line = format!("0::/user.slice/user-1000.slice/app.slice/{name}\n");
            system::group_of_one_app(&line).is_some()
        };
        assert!(of("app-gnome-resonate\\x2drecorder-4711.scope"));
        assert!(!of("app-org.gnome.Terminal-4711.scope"));
        assert!(!of("app-org.kde.konsole-4711.scope"));
        assert!(!of("vte-spawn-1234.scope") && !of("session-2.scope"));
        assert_eq!(system::group_of_one_app("1:memory:/x\n"), None);
    }

    #[test]
    fn the_free_memory_is_known() {
        assert!(free_mb().is_some_and(|mb| mb > 10));
    }
}
