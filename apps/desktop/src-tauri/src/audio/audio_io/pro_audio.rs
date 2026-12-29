//! Gives a sound callback the priority the system keeps for sound ("Pro Audio" on Windows,
//! real time on Linux).
//!
//! Without it the callback is a thread like any other, and on a busy computer it came up to
//! 50 ms late. An output buffer holds about 20 ms, so LTC OUT had a hole every few seconds.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[cfg(windows)]
use rr_diagnostics::{SetModeConfig, SetModeGuard};

/// Lives inside the callback, so that the priority belongs to the thread that plays or records.
#[derive(Default)]
pub(crate) struct ProAudio {
    #[cfg(windows)]
    held: Option<SetModeGuard>,
    #[cfg(target_os = "linux")]
    held: Option<crate::system::fast_thread::SoundThread>,
    #[cfg(target_os = "linux")]
    tried: Option<std::time::Instant>,
    trouble: Trouble,
}

/// For the error callback of the same stream. A broken one calls it without a pause on Linux,
/// and that must not run ahead of everything else.
#[derive(Default, Clone)]
pub(crate) struct Trouble(Arc<AtomicBool>);

impl Trouble {
    pub(crate) fn lower(&self) {
        if !self.0.swap(true, Ordering::Relaxed) {
            #[cfg(target_os = "linux")]
            crate::system::fast_thread::SoundThread::lower();
        }
    }
}

impl ProAudio {
    pub(crate) fn trouble(&self) -> Trouble {
        self.trouble.clone()
    }

    /// Call at the start of every block; only the first call does anything, and one after
    /// trouble. ASIO drivers look after their own thread, and so does macOS.
    #[cfg(windows)]
    pub(crate) fn raise(&mut self) {
        if self.held.is_none() {
            self.held = Some(SetModeGuard::activate(SetModeConfig {
                avoid_core_zero: false,
                enable_mmcss_pro_audio: true,
                prevent_sleep_and_display_off: false,
                timer_resolution_1ms: false,
                webview_gpu_throttle: false,
            }));
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn raise(&mut self) {
        let again = self.trouble.0.load(Ordering::Relaxed);
        if self.tried.is_some() && !again {
            return;
        }
        // RealtimeKit answers only so many questions.
        if self.tried.is_some_and(|t| t.elapsed().as_secs() < 2) {
            return;
        }
        self.tried = Some(std::time::Instant::now());
        self.trouble.0.store(false, Ordering::Relaxed);
        self.held = None;
        self.held = crate::system::fast_thread::SoundThread::raise();
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    pub(crate) fn raise(&mut self) {}
}
