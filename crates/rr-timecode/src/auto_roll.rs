//! Deterministic Auto-Roll state machine with debounce, hold-off, Q9 5s pre-roll stamping,
//! midnight rollover handling, manual override priority, and Q7 free-run loss alert.

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::framerate::FrameRate;
use crate::types::{Timecode, TimecodeFrame};

/// Auto-Roll transport states (`docs/TIMECODE_AND_ROLL.md` §4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AutoRollState {
    /// Waiting for valid incoming timecode.
    Idle,
    /// Valid timecode detected; debouncing continuity before rolling.
    TcDetected,
    /// Actively recording (auto-triggered or manual).
    Recording,
    /// Timecode lost or frozen while auto-rolling; waiting for recovery before stopping.
    HoldOff,
    /// Recording finalized; waiting for fresh advancing timecode.
    Stopped,
}

/// Configuration for [`AutoRollMachine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoRollConfig {
    /// Whether Auto-Roll triggering is enabled.
    pub enabled: bool,
    /// Continuous valid timecode required before starting recording (default `500 ms`, §4.2).
    pub debounce_ms: u64,
    /// Maximum allowed gap between valid frames before considered dropped (default `100 ms`, §4.2).
    pub max_gap_ms: u64,
    /// Hold-off grace period before stopping after TC stops/drops (default `2000 ms`, §4.2).
    pub hold_off_ms: u64,
    /// Pre-roll buffer duration prepended to the take (default `5 s` per Q9 / DESIGN_PHILOSOPHY §4).
    pub pre_roll_secs: u32,
}

impl Default for AutoRollConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            debounce_ms: 500,
            max_gap_ms: 100,
            hold_off_ms: 2_000,
            pre_roll_secs: 5,
        }
    }
}

/// Transport action emitted by [`AutoRollMachine`] transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoRollAction {
    /// Begin recording, flush pre-roll stamped at `pre_roll_start_tc`, and place a WAV `cue `
    /// marker at the exact `cue_frame_tc` (`roll_tc`) per Q9.
    StartRecording {
        roll_tc: Timecode,
        pre_roll_start_tc: Timecode,
        cue_frame_tc: Timecode,
        rate: FrameRate,
        manual: bool,
    },
    /// Stop recording and finalize the take.
    StopRecording { last_tc: Option<Timecode> },
    /// Pause recording (manual override; Auto-Roll timers frozen).
    PauseRecording,
    /// Resume paused recording.
    ResumeRecording,
    /// Mid-take LTC loss during manual roll — keep recording on free-run clock (Q7).
    LtcLostFreeRun { last_tc: Timecode },
    /// External LTC recovered after free-run fallback or hold-off.
    LtcRecovered { tc: Timecode },
}

/// Deterministic Auto-Roll state machine (no internal threads, locks, or allocations).
#[derive(Debug, Clone)]
pub struct AutoRollMachine {
    config: AutoRollConfig,
    state: AutoRollState,
    manual_override: bool,
    paused: bool,
    free_run_alert_active: bool,
    detect_start_ms: Option<u64>,
    hold_off_start_ms: Option<u64>,
    last_frame_ms: Option<u64>,
    last_tc: Option<Timecode>,
    last_rate: FrameRate,
    detect_first_tc: Option<Timecode>,
}

impl AutoRollMachine {
    /// Create a new Auto-Roll state machine starting in [`AutoRollState::Idle`].
    pub fn new(config: AutoRollConfig) -> Self {
        Self {
            config,
            state: AutoRollState::Idle,
            manual_override: false,
            paused: false,
            free_run_alert_active: false,
            detect_start_ms: None,
            hold_off_start_ms: None,
            last_frame_ms: None,
            last_tc: None,
            last_rate: FrameRate::default(),
            detect_first_tc: None,
        }
    }

    pub const fn state(&self) -> AutoRollState {
        self.state
    }

    pub const fn is_manual_override(&self) -> bool {
        self.manual_override
    }

    pub const fn is_paused(&self) -> bool {
        self.paused
    }

    pub const fn is_free_run_alert(&self) -> bool {
        self.free_run_alert_active
    }

    pub const fn config(&self) -> AutoRollConfig {
        self.config
    }

    pub fn set_config(&mut self, config: AutoRollConfig) {
        self.config = config;
    }

    /// Re-enable Auto-Roll after a manual override (`docs/TIMECODE_AND_ROLL.md` §4.4).
    pub fn re_enable_auto_roll(&mut self) {
        self.manual_override = false;
        self.config.enabled = true;
        if self.state == AutoRollState::Stopped {
            self.state = AutoRollState::Idle;
        }
    }

    /// Manual Record command: immediately enters `Recording` and suspends Auto-Roll (§4.4).
    pub fn manual_record(&mut self, tc: Timecode, rate: FrameRate) -> Result<AutoRollAction> {
        tc.validate(rate)?;
        let pre_roll_start_tc = tc.subtract_seconds(self.config.pre_roll_secs, rate)?;
        self.manual_override = true;
        self.paused = false;
        self.free_run_alert_active = false;
        self.state = AutoRollState::Recording;
        self.detect_start_ms = None;
        self.hold_off_start_ms = None;
        self.last_tc = Some(tc);
        self.last_rate = rate;
        Ok(AutoRollAction::StartRecording {
            roll_tc: tc,
            pre_roll_start_tc,
            cue_frame_tc: tc,
            rate,
            manual: true,
        })
    }

    /// Manual Stop command: immediately enters `Stopped` and suspends Auto-Roll (§4.4).
    pub fn manual_stop(&mut self) -> AutoRollAction {
        self.manual_override = true;
        self.paused = false;
        self.free_run_alert_active = false;
        self.state = AutoRollState::Stopped;
        self.detect_start_ms = None;
        self.hold_off_start_ms = None;
        AutoRollAction::StopRecording {
            last_tc: self.last_tc,
        }
    }

    /// Manual Pause command: remains in `Recording`, freezes Auto-Roll timers (§4.4).
    pub fn manual_pause(&mut self) -> Option<AutoRollAction> {
        if self.state == AutoRollState::Recording && !self.paused {
            self.paused = true;
            Some(AutoRollAction::PauseRecording)
        } else {
            None
        }
    }

    /// Manual Resume command from paused state.
    pub fn manual_resume(&mut self, now_ms: u64) -> Option<AutoRollAction> {
        if self.state == AutoRollState::Recording && self.paused {
            self.paused = false;
            self.last_frame_ms = Some(now_ms);
            Some(AutoRollAction::ResumeRecording)
        } else {
            None
        }
    }

    /// Feed a newly decoded valid timecode frame at monotonic timestamp `now_ms`.
    pub fn on_frame(
        &mut self,
        frame: &TimecodeFrame,
        now_ms: u64,
    ) -> Result<Option<AutoRollAction>> {
        let tc = frame.tc;
        let rate = frame.rate;
        tc.validate(rate)?;

        let prev_tc = self.last_tc;
        let prev_ms = self.last_frame_ms;
        let gap_ms = prev_ms.map_or(0, |t| now_ms.saturating_sub(t));
        let max_forward_frames =
            ((self.config.hold_off_ms / 1_000) + 2) as i64 * i64::from(rate.nominal_fps());

        // Treat midnight wrap-around (23:59:59:FF -> 00:00:00:00) as forward +1 progression.
        let advancing = match prev_tc {
            None => true,
            Some(prev) => {
                let delta = Timecode::signed_frame_delta(prev, tc, rate).unwrap_or(0);
                delta > 0 && delta <= max_forward_frames
            }
        };

        self.last_tc = Some(tc);
        self.last_rate = rate;
        self.last_frame_ms = Some(now_ms);

        // During manual override: never auto-start/stop, but report LTC recovery if free-running (Q7).
        if self.manual_override || !self.config.enabled {
            if self.state == AutoRollState::Recording && self.free_run_alert_active && advancing {
                self.free_run_alert_active = false;
                return Ok(Some(AutoRollAction::LtcRecovered { tc }));
            }
            return Ok(None);
        }

        if self.paused {
            return Ok(None);
        }

        match self.state {
            AutoRollState::Idle | AutoRollState::Stopped => {
                if advancing {
                    self.state = AutoRollState::TcDetected;
                    self.detect_start_ms = Some(now_ms);
                    self.detect_first_tc = Some(tc);
                }
                Ok(None)
            }
            AutoRollState::TcDetected => {
                if gap_ms > self.config.max_gap_ms || !advancing {
                    self.state = AutoRollState::Idle;
                    self.detect_start_ms = None;
                    self.detect_first_tc = None;
                    return Ok(None);
                }
                let start_ms = self.detect_start_ms.unwrap_or(now_ms);
                if now_ms.saturating_sub(start_ms) >= self.config.debounce_ms {
                    let roll_tc = self.detect_first_tc.unwrap_or(tc);
                    let pre_roll_start_tc =
                        roll_tc.subtract_seconds(self.config.pre_roll_secs, rate)?;
                    self.state = AutoRollState::Recording;
                    self.detect_start_ms = None;
                    self.detect_first_tc = None;
                    return Ok(Some(AutoRollAction::StartRecording {
                        roll_tc,
                        pre_roll_start_tc,
                        cue_frame_tc: roll_tc,
                        rate,
                        manual: false,
                    }));
                }
                Ok(None)
            }
            AutoRollState::Recording => {
                if gap_ms > self.config.max_gap_ms || !advancing {
                    self.state = AutoRollState::HoldOff;
                    self.hold_off_start_ms = Some(now_ms);
                }
                Ok(None)
            }
            AutoRollState::HoldOff => {
                // Any valid advancing frame before hold-off expires recovers recording seamlessly.
                let hold_start = self.hold_off_start_ms.unwrap_or(now_ms);
                if advancing && now_ms.saturating_sub(hold_start) < self.config.hold_off_ms {
                    self.state = AutoRollState::Recording;
                    self.hold_off_start_ms = None;
                    return Ok(Some(AutoRollAction::LtcRecovered { tc }));
                }
                Ok(None)
            }
        }
    }

    /// Periodic tick at monotonic timestamp `now_ms` to evaluate timeout gaps and hold-off expiry.
    pub fn poll(&mut self, now_ms: u64) -> Option<AutoRollAction> {
        if self.paused {
            return None;
        }

        let gap_ms = self.last_frame_ms.map_or(0, |t| now_ms.saturating_sub(t));

        // Manual recording + LTC dropout -> NEVER stop rolling; emit Q7 free-run alert once.
        if self.manual_override || !self.config.enabled {
            if self.state == AutoRollState::Recording
                && !self.free_run_alert_active
                && self.last_frame_ms.is_some()
                && gap_ms > self.config.max_gap_ms
            {
                if let Some(last_tc) = self.last_tc {
                    self.free_run_alert_active = true;
                    return Some(AutoRollAction::LtcLostFreeRun { last_tc });
                }
            }
            return None;
        }

        match self.state {
            AutoRollState::TcDetected => {
                if gap_ms > self.config.max_gap_ms {
                    self.state = AutoRollState::Idle;
                    self.detect_start_ms = None;
                    self.detect_first_tc = None;
                }
                None
            }
            AutoRollState::Recording => {
                if gap_ms > self.config.max_gap_ms {
                    self.state = AutoRollState::HoldOff;
                    self.hold_off_start_ms = Some(now_ms);
                }
                None
            }
            AutoRollState::HoldOff => {
                let start = self.hold_off_start_ms.unwrap_or(now_ms);
                if now_ms.saturating_sub(start) >= self.config.hold_off_ms {
                    self.state = AutoRollState::Stopped;
                    self.hold_off_start_ms = None;
                    return Some(AutoRollAction::StopRecording {
                        last_tc: self.last_tc,
                    });
                }
                None
            }
            AutoRollState::Idle | AutoRollState::Stopped => None,
        }
    }
}
