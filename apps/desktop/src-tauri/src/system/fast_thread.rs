//! Puts single threads ahead of other programs on Linux and Mac. On Windows the whole program
//! has high priority (`rr_diagnostics::full_speed`), and its sound threads "Pro Audio".
//!
//! Linux allows it to members of the group `audio` on some systems, and otherwise through
//! RealtimeKit, which every desktop with PipeWire has. A sound thread there runs before
//! everything else, so one that no longer pauses would stop the computer, and Linux ends a
//! program for it. Such a thread loses its priority first (`watchdog`). The Mac gives sound
//! threads their priority itself.

/// `std::thread::spawn` ends the calling thread if the system has no room for another one. This
/// says so instead.
pub fn spawn<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<std::thread::JoinHandle<T>, String> {
    #[cfg(test)]
    if NO_ROOM.get() {
        return Err("the system cannot start another thread (test)".into());
    }
    std::thread::Builder::new()
        .name(name.into())
        .spawn(work)
        .map_err(|e| format!("the system cannot start another thread: {e}"))
}

#[cfg(test)]
thread_local! {
    /// [`spawn`] fails when called from this thread.
    pub static NO_ROOM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A thread between the sound and the drive. It works like any other if the system refuses.
pub fn for_disk() {
    #[cfg(target_os = "linux")]
    linux::for_disk();
    #[cfg(target_os = "macos")]
    // SAFETY: changes only the calling thread.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
    }
}

#[cfg(target_os = "linux")]
pub use linux::SoundThread;

#[cfg(target_os = "linux")]
mod linux {
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::sync::Once;
    use std::time::Duration;

    /// Above every normal program and below the sound server.
    const LEVEL: i32 = 15;
    const NICE: i32 = -11;
    /// Longest work without a pause, in microseconds. RealtimeKit asks for the second one, and
    /// there Linux ends the program.
    const WARN_US: libc::rlim_t = 100_000;
    const END_US: libc::rlim_t = 200_000;

    /// Linux refuses the change if the second one is taken away with it.
    const NORMAL: i32 = libc::SCHED_OTHER | libc::SCHED_RESET_ON_FORK;

    /// The threads that run ahead now. 0 = free place.
    static AHEAD: [AtomicI32; 32] = [const { AtomicI32::new(0) }; 32];

    fn set(thread: i32, policy: i32, level: i32) -> bool {
        // SAFETY: all zero is a valid value, and the call only reads it.
        unsafe {
            let mut p: libc::sched_param = std::mem::zeroed();
            p.sched_priority = level;
            libc::sched_setscheduler(thread, policy, &p) == 0
        }
    }

    /// Runs when a thread did not pause for `WARN_US`. Only calls that a signal may make.
    extern "C" fn too_long(_: libc::c_int) {
        // SAFETY: the address of errno belongs to this thread.
        let errno = unsafe { *libc::__errno_location() };
        for t in &AHEAD {
            let thread = t.load(Ordering::Relaxed);
            if thread != 0 {
                set(thread, NORMAL, 0);
            }
        }
        // SAFETY: as above.
        unsafe { *libc::__errno_location() = errno };
    }

    fn limit(warn: libc::rlim_t, end: Option<libc::rlim_t>) -> bool {
        // SAFETY: `l` outlives both calls.
        unsafe {
            let mut l: libc::rlimit = std::mem::zeroed();
            if libc::getrlimit(libc::RLIMIT_RTTIME, &mut l) != 0 {
                return false;
            }
            l.rlim_max = end.unwrap_or(l.rlim_max).min(l.rlim_max);
            l.rlim_cur = warn.min(l.rlim_max);
            libc::setrlimit(libc::RLIMIT_RTTIME, &l) == 0
        }
    }

    /// True if a thread that does not pause loses its priority.
    fn watchdog() -> bool {
        static ONCE: Once = Once::new();
        static READY: AtomicI32 = AtomicI32::new(0);
        ONCE.call_once(|| {
            // SAFETY: `too_long` makes only calls that are allowed in a signal.
            let set = unsafe {
                let mut a: libc::sigaction = std::mem::zeroed();
                a.sa_sigaction = too_long as extern "C" fn(libc::c_int) as usize;
                a.sa_flags = libc::SA_RESTART;
                libc::sigaction(libc::SIGXCPU, &a, std::ptr::null_mut()) == 0
            };
            READY.store((set && limit(WARN_US, None)).into(), Ordering::Release);
        });
        READY.load(Ordering::Acquire) != 0
    }

    /// Waits for an answer, so never on the thread itself.
    fn ask_realtime_kit(method: &str, thread: i32, level: impl dbus::arg::Append) -> bool {
        const NAME: &str = "org.freedesktop.RealtimeKit1";
        let Ok(bus) = dbus::blocking::Connection::new_system() else {
            return false;
        };
        let kit = bus.with_proxy(
            NAME,
            "/org/freedesktop/RealtimeKit1",
            Duration::from_secs(5),
        );
        kit.method_call::<(), _, _, _>(NAME, method, (thread as u64, level))
            .is_ok()
    }

    fn me() -> i32 {
        // SAFETY: has no arguments and cannot fail.
        unsafe { libc::gettid() }
    }

    pub fn for_disk() {
        // SAFETY: 0 = the calling thread.
        if unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, NICE) } == 0 {
            return;
        }
        let thread = me();
        let _ = std::thread::Builder::new()
            .name("rr-priority".into())
            .spawn(move || ask_realtime_kit("MakeThreadHighPriority", thread, NICE));
    }

    /// The place of a sound thread in `AHEAD`, for as long as it runs ahead.
    pub struct SoundThread(&'static AtomicI32);

    impl SoundThread {
        /// The calling thread. `None` = there is no place or no watchdog.
        pub fn raise() -> Option<Self> {
            if !watchdog() {
                return None;
            }
            let thread = me();
            let free = |t: &&AtomicI32| {
                t.compare_exchange(0, thread, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
            };
            let place = Self(AHEAD.iter().find(free)?);
            if !set(0, libc::SCHED_RR | libc::SCHED_RESET_ON_FORK, LEVEL) {
                let ask = move || {
                    let ok = limit(WARN_US, Some(END_US))
                        && ask_realtime_kit("MakeThreadRealtime", thread, LEVEL as u32);
                    if !ok {
                        crate::system::error_log::note("the system gives sound no priority");
                    }
                };
                let _ = std::thread::Builder::new()
                    .name("rr-priority".into())
                    .spawn(ask);
            }
            Some(place)
        }

        /// The calling thread runs like any other again.
        pub fn lower() {
            set(0, NORMAL, 0);
        }
    }

    impl Drop for SoundThread {
        fn drop(&mut self) {
            self.0.store(0, Ordering::Release);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::time::Instant;

        fn policy() -> i32 {
            // SAFETY: 0 = the calling thread.
            unsafe { libc::sched_getscheduler(0) & !libc::SCHED_RESET_ON_FORK }
        }

        /// The system may refuse, then there is nothing to test.
        fn raised() -> Option<SoundThread> {
            let place = SoundThread::raise().expect("place");
            let began = Instant::now();
            while policy() != libc::SCHED_RR {
                if began.elapsed() > Duration::from_secs(2) {
                    eprintln!("NOT TESTED: no priority for sound here");
                    return None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Some(place)
        }

        #[test]
        fn a_sound_thread_runs_ahead_until_it_is_lowered() {
            std::thread::spawn(|| {
                if let Some(_place) = raised() {
                    let child = std::thread::spawn(policy).join().expect("child");
                    assert_eq!(child, libc::SCHED_OTHER, "only this one");
                    SoundThread::lower();
                    assert_eq!(policy(), libc::SCHED_OTHER);
                }
            })
            .join()
            .expect("thread");
        }

        /// Without the watchdog Linux would end the whole program here.
        #[test]
        fn a_thread_that_never_pauses_loses_its_priority() {
            std::thread::spawn(|| {
                if let Some(_place) = raised() {
                    let began = Instant::now();
                    while policy() == libc::SCHED_RR {
                        assert!(began.elapsed() < Duration::from_secs(3), "still ahead");
                    }
                    assert!(began.elapsed() > Duration::from_millis(50));
                }
            })
            .join()
            .expect("thread");
        }
    }
}
