//! Cart state machine bridging Tauri commands to live `cpal` I/O, Poly BWF disk recording,
//! real WAV/tone playback, and Rust workspace crates.
//!
//! The backend is the single source of truth for transport, slate and take state: the UI
//! only reflects what this engine reports.

mod setup;

mod health;

mod roll;

use rr_core::{ToneConfig, ToneGenerator};

use crate::audio::audio_io::LiveAudioSession;
use crate::audio::audio_output::LiveAudioOutput;
use crate::audio::meter_engine::MeterProcessor;
use crate::cart::rolling::RollingTake;
use crate::cart::seed::{build_default_monitor, build_default_tracks, DEFAULT_TRACK_COUNT};
use crate::cart::types::{FullStateDto, UiTransportState};
use crate::drives::Copies;
use crate::playback::playback_bridge::AudioPlaybackEngine;
use crate::takes::always_record_bridge::AlwaysRecordEngine;
use crate::takes::recorder_bridge::DiskRecorder;
use crate::timecode::mtc_in::SharedMtc;
use crate::timecode::tc_clock::{parse_frame_rate, TimecodeClock};
use crate::timecode::tc_engine::TcEngine;
use crate::timecode::tc_settings::{TcSaved, TcSettings};

/// Banner codes owned by the backend health monitor (raised and cleared automatically).
pub const BANNER_AUDIO_DEVICE: &str = "AUDIO_DEVICE";
/// The interface could not be opened, or is silent. Stays until audio arrives.
pub const BANNER_AUDIO_OPEN: &str = "AUDIO_OPEN";
pub const BANNER_DROPOUT: &str = "DROPOUT";
pub const BANNER_REC_FAIL: &str = "REC_FAIL";
pub const BANNER_BACKUP_FAIL: &str = "BACKUP_FAIL";
pub const BANNER_UNPATCHED: &str = "UNPATCHED";
pub const BANNER_AUDIO_RESTART: &str = "AUDIO_RESTART";
pub const BANNER_AUDIO_RATE: &str = "AUDIO_RATE";
pub const BANNER_NO_INPUT: &str = "NO_INPUT";
pub const BANNER_PREROLL_SHORT: &str = "PREROLL_SHORT";
pub const BANNER_LTC_LOST: &str = "LTC_LOST";
/// Timecode slowly runs away from the sound card in a take.
pub const BANNER_TC_DRIFT: &str = "TC_DRIFT";
/// The incoming LTC runs at another frame rate than the project (Q8).
pub const BANNER_FPS_MISMATCH: &str = "FPS_MISMATCH";
pub const BANNER_TAKE_LOG: &str = "TAKE_LOG";
pub const BANNER_ALWAYS_RECORD: &str = "ALWAYS_RECORD";
/// The 1 kHz tone was switched on but does not sound.
pub const BANNER_TONE: &str = "TONE";
/// A job beside the take has a fault in the program itself.
pub const BANNER_SIDE_FAULT: &str = "SIDE_FAULT";

pub struct DesktopEngine {
    pub state: FullStateDto,
    pub audio: LiveAudioSession,
    pub audio_out: LiveAudioOutput,
    pub recorder: DiskRecorder,
    pub playback: AudioPlaybackEngine,
    pub always_record: AlwaysRecordEngine,
    pub(crate) meters: MeterProcessor,
    tone: ToneGenerator,
    pub(crate) clock: TimecodeClock,
    pub(crate) tc: TcEngine,
    /// Timecode over MIDI. The bridges open its port.
    pub(crate) mtc: SharedMtc,
    pub(crate) tc_saved: TcSaved,
    pub(crate) rolling: RollingTake,
    pub(crate) copies: Copies,
    /// Test-only escape hatch: allow rolling with no interface (writes nothing but what the
    /// test pushes). Never set by the app — rolling without an input is refused.
    pub(crate) allow_offline_record: bool,
    /// The installer of a newer build is taking over: no take may start any more.
    pub(crate) installing_update: bool,
    /// The power supply was connected at some time since the start.
    pub(crate) had_mains: bool,
    pub(crate) listening: crate::takes::take_listen::Listening,
    pub(crate) auto_roll: crate::timecode::auto_roll::AutoRoll,
    pub(crate) test_minute: crate::takes::test_minute::TestMinute,
    /// A take to be started because a crash cut one off.
    pub(crate) roll_again: Option<crate::takes::roll_again::RollAgain>,
    pub(crate) last_take_seq: u64,
    /// A take that was repaired after an interruption and still has to be hashed.
    pub(crate) recovered_takes: Vec<String>,
    /// What is changed on the console while a take rolls.
    pub(crate) console_log: crate::remote::console_log::ConsoleLog,
    /// Incremented whenever backend state changes outside a UI command (remote control).
    pub(crate) state_rev: u64,
}

impl Default for DesktopEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopEngine {
    pub fn new() -> Self {
        Self::with_folders(None, None)
    }

    /// Start in the given recording folders (`None` = the default folder / no backup).
    pub fn with_folders(primary: Option<&str>, backup: Option<&str>) -> Self {
        let (bus_tx, bus_rx) = crossbeam_channel::bounded::<(Vec<f32>, usize, u32)>(16);
        let recorder = DiskRecorder::new();
        let clock = TimecodeClock::default();
        let fps = "23.976".to_owned();
        let tc = TcEngine::new(TcSettings::default(), parse_frame_rate(&fps));
        let mut engine = Self {
            state: FullStateDto {
                project: "UNTITLED_SHOW".into(),
                roll: "S001".into(),
                scene: "1".into(),
                take: 1,
                notes: String::new(),
                fps,
                sample_rate: 48_000,
                bit_depth: 24,
                pre_roll_secs: 5,
                transport: UiTransportState::Idle,
                timecode: "00:00:00:00".into(),
                tc_source: String::new(),
                tc_locked: false,
                tc_status: String::new(),
                user_bits: String::new(),
                tc_mode: tc.settings.mode,
                ubits_config: tc.settings.ubits.clone(),
                auto_roll: "off".into(),
                tone_active: false,
                hold_tone_on_rec: false,
                wild_armed: false,
                prep_mode: false,
                drives: Vec::new(),
                power: None,
                tracks: build_default_tracks(DEFAULT_TRACK_COUNT),
                takes: Vec::new(),
                monitor: build_default_monitor(),
                banners: Vec::new(),
                dpc_peak_us: 0,
                dpc_p99_us: 0,
                dpc_severity: "NONE".into(),
                show_rev: 0,
            },
            audio: {
                let a = LiveAudioSession::new(64);
                a.set_bus_monitor_tx(Some(bus_tx));
                a
            },
            audio_out: {
                let mut o = LiveAudioOutput::new(DEFAULT_TRACK_COUNT);
                o.set_live_rx(bus_rx);
                o
            },
            recorder,
            playback: AudioPlaybackEngine::new(),
            always_record: AlwaysRecordEngine::new(),
            meters: MeterProcessor::new(DEFAULT_TRACK_COUNT),
            tone: ToneGenerator::new(48_000, ToneConfig::default()),
            clock,
            tc,
            mtc: SharedMtc::default(),
            tc_saved: TcSaved::default(),
            rolling: RollingTake::default(),
            copies: Copies::default(),
            allow_offline_record: false,
            installing_update: false,
            had_mains: false,
            listening: crate::takes::take_listen::Listening::default(),
            auto_roll: crate::timecode::auto_roll::AutoRoll::default(),
            test_minute: crate::takes::test_minute::TestMinute::default(),
            roll_again: None,
            last_take_seq: 0,
            recovered_takes: Vec::new(),
            console_log: crate::remote::console_log::ConsoleLog::default(),
            state_rev: 0,
        };
        engine.reopen_folders(primary, backup);
        let pdir = std::path::PathBuf::from(engine.recorder.storage_paths().primary_dir);
        engine.read_show(&pdir);
        engine.find_backup_copies();
        engine.recovered_takes = engine.recover_interrupted_takes();
        engine.refresh_drives();
        engine.update_tc();
        engine
    }

    /// Current primary recording folder.
    pub fn recorder_primary_dir(&self) -> String {
        self.recorder.storage_paths().primary_dir
    }

    pub fn bump_state_rev(&mut self) {
        self.state_rev = self.state_rev.wrapping_add(1);
    }

    pub fn is_recording(&self) -> bool {
        self.state.transport == UiTransportState::Recording
    }

    pub fn utc_offset_secs(&self) -> i64 {
        self.clock.utc_offset_secs()
    }

    /// Sample rate actually in effect (live device rate, else the project rate).
    pub fn effective_sample_rate(&self) -> u32 {
        if self.audio.live_active {
            self.audio.active_sample_rate
        } else {
            self.state.sample_rate
        }
    }

    fn armed_count(&self) -> usize {
        self.state
            .tracks
            .iter()
            .filter(|t| t.armed && !t.ltc_channel)
            .count()
    }

    pub fn toggle_tone(&mut self) -> &FullStateDto {
        self.state.tone_active = !self.state.tone_active;
        self.tone.set_active(self.state.tone_active);
        self.clear_banner(BANNER_TONE);
        let output = self.listen_output();
        self.playback
            .set_tone_active(self.state.tone_active, &output);
        &self.state
    }

    /// Where takes and the tone are heard: the output that is on, else the one in Settings.
    fn listen_output(&self) -> String {
        let out = self.audio_out.snapshot();
        match &out.selected_device_id {
            Some(id) if out.sounding() => id.strip_prefix("out:").unwrap_or(id).to_owned(),
            _ => self.audio.active_output_id.clone(),
        }
    }

    /// Stop what plays and say where the next take goes.
    pub(crate) fn prepare_playback(&mut self) -> Result<(u64, String), String> {
        if self.is_recording() {
            return Err("Capture Always Wins: playback is blocked while recording".into());
        }
        Ok((self.playback.next_turn(), self.listen_output()))
    }

    pub fn stop_playback(&mut self) {
        self.playback.stop_playback();
    }

    /// LTC channel = hardware input patched to the track flagged as LTC.
    pub(crate) fn ltc_input_channel(&self) -> Option<usize> {
        self.state
            .tracks
            .iter()
            .find(|t| t.ltc_channel)
            .and_then(|t| t.input_source)
    }

    pub fn check_ui_close(&mut self) -> Result<(), String> {
        let msg = if self.is_recording() {
            "RECORDING ACTIVE — STOP BEFORE CLOSING"
        } else if self.recorder.must_stay_open() {
            "STILL WRITING THE LAST TAKE TO A SLOW DRIVE — TRY AGAIN IN A MINUTE"
        } else {
            return Ok(());
        };
        self.push_banner("CRITICAL", "CLOSE_GUARD", msg);
        Err(msg.into())
    }

    /// BEXT TimeReference (samples since midnight) of absolute capture frame `abs`, from the
    /// cart's master timecode clock.
    pub fn capture_time_reference(&mut self, abs: u64) -> u64 {
        self.update_tc();
        self.tc.position_at(abs)
    }
}

#[cfg(test)]
#[path = "show_folder_tests.rs"]
mod show_folder_tests;

#[cfg(test)]
#[path = "engine_bridge_tests.rs"]
mod tests;
