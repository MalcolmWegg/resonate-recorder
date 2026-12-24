//! Gives a sound callback the priority Windows keeps for sound ("Pro Audio").
//!
//! Without it the callback is a thread like any other, and on a busy computer it came up to
//! 50 ms late. An output buffer holds about 20 ms, so LTC OUT had a hole every few seconds.

use rr_diagnostics::{SetModeConfig, SetModeGuard};

/// Lives inside the callback, so that the priority belongs to the thread that plays or records.
#[derive(Default)]
pub(crate) struct ProAudio(Option<SetModeGuard>);

impl ProAudio {
    /// Call at the start of every block; only the first call does anything. ASIO drivers look
    /// after their own thread, and Linux and macOS give theirs priority by themselves.
    pub(crate) fn raise(&mut self) {
        if cfg!(windows) && self.0.is_none() {
            self.0 = Some(SetModeGuard::activate(SetModeConfig {
                avoid_core_zero: false,
                enable_mmcss_pro_audio: true,
                prevent_sleep_and_display_off: false,
                timer_resolution_1ms: false,
                webview_gpu_throttle: false,
            }));
        }
    }
}
