//! Keeps the computer awake for as long as the program is open. It cannot stop someone who
//! closes the lid or chooses Sleep.

use std::process::Child;
#[cfg(not(windows))]
use std::process::{Command, Stdio};

/// Keep it on the main thread: on Windows the request ends with the thread that made it.
#[derive(Default)]
pub struct KeepAwake {
    #[cfg(windows)]
    guard: Option<rr_diagnostics::SetModeGuard>,
    /// A small system program that holds the request for as long as it runs.
    helper: Option<Child>,
}

impl KeepAwake {
    pub fn start() -> Self {
        let mut me = Self::default();
        me.ask();
        me
    }

    #[cfg(windows)]
    fn ask(&mut self) {
        self.guard = Some(rr_diagnostics::SetModeGuard::activate(
            rr_diagnostics::SetModeConfig {
                avoid_core_zero: false,
                enable_mmcss_pro_audio: false,
                prevent_sleep_and_display_off: true,
                timer_resolution_1ms: true,
                webview_gpu_throttle: false,
            },
        ));
    }

    /// Both helpers end by themselves when this program is gone, also after a crash.
    #[cfg(not(windows))]
    fn ask(&mut self) {
        let mut cmd = if cfg!(target_os = "macos") {
            let mut c = Command::new("caffeinate");
            c.args(["-d", "-i", "-s", "-w", &std::process::id().to_string()]);
            c
        } else {
            let mut c = Command::new("systemd-inhibit");
            c.args(["--what=idle:sleep", "--mode=block"]);
            c.args([
                "--who=Resonate Recorder",
                "--why=The recorder is open",
                "cat",
            ]);
            c
        };
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        match cmd.spawn() {
            Ok(child) => self.helper = Some(child),
            Err(e) => crate::system::error_log::note_error("the computer may fall asleep", e),
        }
    }

    fn let_go(&mut self) {
        if let Some(mut helper) = self.helper.take() {
            // `cat` ends when its input closes and takes `systemd-inhibit` with it.
            drop(helper.stdin.take());
            if cfg!(target_os = "macos") {
                let _ = helper.kill();
            }
            let _ = helper.wait();
        }
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        self.let_go();
    }
}
