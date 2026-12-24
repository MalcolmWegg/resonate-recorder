//! Active DPC Reduction ("Set Mode", `docs/RELIABILITY_AND_DPC.md` §2.2).
//!
//! Applies Core-0 avoidance affinity, MMCSS `"Pro Audio"` thread elevation, sleep/display
//! prevention (`SetThreadExecutionState`), and 1 ms timer resolution (`timeBeginPeriod(1)`),
//! automatically reverting resources cleanly on [`Drop`].

use serde::{Deserialize, Serialize};

/// Configuration for active DPC reduction during live recording sessions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetModeConfig {
    /// Pin RT audio thread away from Core 0 (defaults to highest-numbered logical core).
    pub avoid_core_zero: bool,
    /// Elevate RT thread to Windows MMCSS `"Pro Audio"` (`AVRT_PRIORITY_CRITICAL`).
    pub enable_mmcss_pro_audio: bool,
    /// Prevent OS S3/S4 sleep and display-off while daemon is active.
    pub prevent_sleep_and_display_off: bool,
    /// Request 1 ms system timer resolution (`timeBeginPeriod(1)`).
    pub timer_resolution_1ms: bool,
    /// Optional WebView2 GPU throttle (30 fps cap while recording to reduce GPU DPC spikes).
    pub webview_gpu_throttle: bool,
}

impl Default for SetModeConfig {
    fn default() -> Self {
        Self {
            avoid_core_zero: true,
            enable_mmcss_pro_audio: true,
            prevent_sleep_and_display_off: true,
            timer_resolution_1ms: true,
            webview_gpu_throttle: false,
        }
    }
}

/// Snapshot of which Set Mode mitigations are currently active on this host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetModeStatus {
    pub assigned_rt_core: Option<usize>,
    pub core_affinity_applied: bool,
    pub mmcss_applied: bool,
    pub sleep_prevented: bool,
    pub timer_1ms_applied: bool,
    pub webview_gpu_throttle: bool,
}

/// Select the preferred non-Core-0 CPU core index given `logical_cpu_count`.
#[inline]
pub fn select_non_core_zero(logical_cpu_count: usize) -> Option<usize> {
    if logical_cpu_count <= 1 {
        None
    } else {
        Some(logical_cpu_count - 1)
    }
}

/// RAII guard maintaining active DPC reduction mitigations until dropped.
pub struct SetModeGuard {
    config: SetModeConfig,
    status: SetModeStatus,
    #[cfg(windows)]
    mmcss_handle: isize,
}

impl SetModeGuard {
    /// Activate Set Mode mitigations on the current process/thread (best-effort, never panics).
    pub fn activate(config: SetModeConfig) -> Self {
        let cpu_count = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        let preferred_core = if config.avoid_core_zero {
            select_non_core_zero(cpu_count)
        } else {
            None
        };

        #[cfg(windows)]
        {
            let (core_ok, mmcss_handle, sleep_ok, timer_ok) =
                windows_set_mode::apply(&config, preferred_core);
            Self {
                status: SetModeStatus {
                    assigned_rt_core: preferred_core,
                    core_affinity_applied: core_ok,
                    mmcss_applied: mmcss_handle != 0,
                    sleep_prevented: sleep_ok,
                    timer_1ms_applied: timer_ok,
                    webview_gpu_throttle: config.webview_gpu_throttle,
                },
                config,
                mmcss_handle,
            }
        }

        #[cfg(not(windows))]
        {
            Self {
                status: SetModeStatus {
                    assigned_rt_core: preferred_core,
                    core_affinity_applied: preferred_core.is_some(),
                    mmcss_applied: false,
                    sleep_prevented: config.prevent_sleep_and_display_off,
                    timer_1ms_applied: false,
                    webview_gpu_throttle: config.webview_gpu_throttle,
                },
                config,
            }
        }
    }

    /// Inspect active Set Mode mitigation status.
    pub fn status(&self) -> &SetModeStatus {
        &self.status
    }

    /// Re-verify mitigations (called periodically every 30s by watchdog per `RELIABILITY_AND_DPC.md` §2.2).
    pub fn reverify(&mut self) -> &SetModeStatus {
        #[cfg(windows)]
        {
            if self.config.prevent_sleep_and_display_off {
                self.status.sleep_prevented = windows_set_mode::apply_sleep_block();
            }
        }
        let _ = &self.config;
        &self.status
    }
}

impl Drop for SetModeGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            windows_set_mode::revert(
                self.mmcss_handle,
                self.status.sleep_prevented,
                self.status.timer_1ms_applied,
            );
        }
    }
}

#[cfg(windows)]
mod windows_set_mode {
    use super::SetModeConfig;

    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;
    const AVRT_PRIORITY_CRITICAL: i32 = 2;
    /// `Pro Audio` in UTF-16 with its closing zero; a constant, because sound callbacks ask too.
    const PRO_AUDIO: [u16; 10] = [80, 114, 111, 32, 65, 117, 100, 105, 111, 0];

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThread() -> isize;
        fn SetThreadAffinityMask(h_thread: isize, dw_thread_affinity_mask: usize) -> usize;
        fn SetThreadExecutionState(es_flags: u32) -> u32;
    }

    #[link(name = "winmm")]
    extern "system" {
        fn timeBeginPeriod(u_period: u32) -> u32;
        fn timeEndPeriod(u_period: u32) -> u32;
    }

    #[link(name = "avrt")]
    extern "system" {
        fn AvSetMmThreadCharacteristicsW(task_name: *const u16, task_index: *mut u32) -> isize;
        fn AvSetMmThreadPriority(avrt_handle: isize, priority: i32) -> i32;
        fn AvRevertMmThreadCharacteristics(avrt_handle: isize) -> i32;
    }

    pub fn apply(config: &SetModeConfig, core: Option<usize>) -> (bool, isize, bool, bool) {
        let mut core_ok = false;
        if let Some(c) = core {
            if c < usize::BITS as usize {
                // SAFETY: Valid current pseudo-handle and single-bit affinity mask.
                let prev = unsafe { SetThreadAffinityMask(GetCurrentThread(), 1usize << c) };
                core_ok = prev != 0;
            }
        }

        let mut mmcss_handle = 0isize;
        if config.enable_mmcss_pro_audio {
            let mut task_index = 0u32;
            // SAFETY: NUL-terminated UTF-16 string and valid mutable task_index.
            mmcss_handle =
                unsafe { AvSetMmThreadCharacteristicsW(PRO_AUDIO.as_ptr(), &mut task_index) };
            if mmcss_handle != 0 {
                // SAFETY: Valid handle returned by AvSetMmThreadCharacteristicsW.
                unsafe {
                    AvSetMmThreadPriority(mmcss_handle, AVRT_PRIORITY_CRITICAL);
                }
            }
        }

        let sleep_ok = if config.prevent_sleep_and_display_off {
            apply_sleep_block()
        } else {
            false
        };

        let timer_ok = if config.timer_resolution_1ms {
            // SAFETY: Standard winmm timer resolution request (paired with timeEndPeriod in Drop).
            unsafe { timeBeginPeriod(1) == 0 }
        } else {
            false
        };

        (core_ok, mmcss_handle, sleep_ok, timer_ok)
    }

    pub fn apply_sleep_block() -> bool {
        // SAFETY: Valid execution state bitmask flags.
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) != 0
        }
    }

    pub fn revert(mmcss_handle: isize, sleep_prevented: bool, timer_1ms_applied: bool) {
        if mmcss_handle != 0 {
            // SAFETY: Handle obtained from AvSetMmThreadCharacteristicsW.
            unsafe {
                AvRevertMmThreadCharacteristics(mmcss_handle);
            }
        }
        if sleep_prevented {
            // SAFETY: Restores default OS sleep/display policy.
            unsafe {
                SetThreadExecutionState(ES_CONTINUOUS);
            }
        }
        if timer_1ms_applied {
            // SAFETY: Paired with timeBeginPeriod(1).
            unsafe {
                timeEndPeriod(1);
            }
        }
    }
}
