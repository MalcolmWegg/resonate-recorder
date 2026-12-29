//! Cart state machine bridging Tauri commands to live `cpal` I/O, Poly BWF disk recording,
//! real WAV/tone playback, and Rust workspace crates.
//!
//! The backend is the single source of truth for transport, slate and take state: the UI
//! only reflects what this engine reports.

use std::time::Duration;

use rr_core::{ToneConfig, ToneGenerator};
use rr_storage::{scene_step_letter, scene_step_number};

use crate::audio::audio_io::{InputRestarts, LiveAudioSession};
use crate::audio::audio_output::LiveAudioOutput;
use crate::audio::meter_engine::MeterProcessor;
use crate::cart::seed::{build_default_monitor, build_default_tracks, DEFAULT_TRACK_COUNT};
use crate::cart::types::{BannerDto, FullStateDto, MeterFrameDto, TakeDto, UiTransportState};
use crate::playback::playback_bridge::AudioPlaybackEngine;
use crate::takes::always_record_bridge::AlwaysRecordEngine;
use crate::takes::persistence_bridge::{persist_takes, save_error, save_manifest_to_disk};
use crate::takes::recorder_bridge::{
    build_start_params, bytes_per_sec, DiskRecorder, StoragePathsDto,
};
use crate::takes::take_journal::{join_notes, TakeJournal, BANNER_FOLDER, BANNER_TAKE_RECOVERED};
use crate::takes::take_parts::{entries, first_stem};
use crate::timecode::mtc_in::SharedMtc;
use crate::timecode::tc_clock::{
    format_duration_hms, is_valid_fps_label, parse_frame_rate, samples_to_tc_str, TimecodeClock,
};
use crate::timecode::tc_engine::{TcEngine, LTC_LOST_NOTE};
use crate::timecode::tc_settings::TcSettings;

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
    /// Write the running clock to the settings file (off in tests).
    pub(crate) persist_tc: bool,
    /// When the clock was saved, and what it ran on then (`TcEngine::source`).
    pub(crate) tc_saved_at: Option<(std::time::Instant, Option<bool>)>,
    frame_counter: u64,
    rec_start_tc: String,
    /// True when the current take is fed by a live capture stream (detach on stop).
    rec_live: bool,
    /// Test-only escape hatch: allow rolling with no interface (writes nothing but what the
    /// test pushes). Never set by the app — rolling without an input is refused.
    pub(crate) allow_offline_record: bool,
    /// The installer of a newer build is taking over: no take may start any more.
    pub(crate) installing_update: bool,
    /// The power supply was connected at some time since the start.
    pub(crate) had_mains: bool,
    /// Copies, reports and checksum lists to be made between takes.
    pub(crate) owed: crate::drives::roll_delivery::Owed,
    pub(crate) cards: crate::drives::cards::Cards,
    pub(crate) third: crate::drives::third_copy::Third,
    pub(crate) listening: crate::takes::take_listen::Listening,
    pub(crate) drives_known: crate::drives::drive_identity::Known,
    pub(crate) auto_roll: crate::timecode::auto_roll::AutoRoll,
    /// A take to be started because a crash cut one off.
    pub(crate) roll_again: Option<crate::takes::roll_again::RollAgain>,
    rec_sample_rate: u32,
    rec_drop_base: u64,
    rec_left_out_base: u64,
    /// Restarts of the input before this take.
    restarts_base: u64,
    pub(crate) last_take_seq: u64,
    /// Description of the rolling take, left on the drive if the app or computer stops.
    journal: Option<TakeJournal>,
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
            persist_tc: false,
            tc_saved_at: None,
            frame_counter: 0,
            rec_start_tc: "00:00:00:00".into(),
            rec_live: false,
            allow_offline_record: false,
            installing_update: false,
            had_mains: false,
            owed: crate::drives::roll_delivery::Owed::default(),
            cards: crate::drives::cards::Cards::default(),
            third: crate::drives::third_copy::Third::default(),
            listening: crate::takes::take_listen::Listening::default(),
            drives_known: crate::drives::drive_identity::Known::default(),
            auto_roll: crate::timecode::auto_roll::AutoRoll::default(),
            roll_again: None,
            rec_sample_rate: 48_000,
            rec_drop_base: 0,
            rec_left_out_base: 0,
            restarts_base: 0,
            last_take_seq: 0,
            journal: None,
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

    /// What a take takes up per second on each drive with the present settings.
    pub(crate) fn recording_bytes_per_sec(&self) -> u64 {
        bytes_per_sec(
            self.effective_sample_rate(),
            self.state.bit_depth,
            self.armed_count(),
        )
    }

    pub fn refresh_drives(&mut self) {
        let bps = self.recording_bytes_per_sec();
        // Each drive its own count: a card is handed over on the strength of it.
        let count = |ok: fn(&TakeDto) -> bool| self.state.takes.iter().filter(|t| ok(t)).count();
        let read_back = [
            count(|t| t.sha256.is_some()),
            count(|t| t.mirror_verified == Some(true)),
        ];
        let mut drives = self.recorder.build_drive_dtos(read_back, bps);
        for d in &mut drives {
            if self.is_ejected(std::path::Path::new(&d.path)) {
                d.status = "EJECTED".into();
            }
        }
        self.state.drives = drives;
    }

    pub fn get_storage_paths(&self) -> StoragePathsDto {
        self.recorder.storage_paths()
    }

    pub fn set_storage_paths(
        &mut self,
        primary_dir: String,
        backup_dir: Option<String>,
    ) -> Result<StoragePathsDto, String> {
        let before = self.recorder_primary_dir();
        let updated = self.recorder.set_storage_paths(primary_dir, backup_dir)?;
        self.clear_banner(BANNER_FOLDER);
        if updated.primary_dir != before {
            // Another folder has a take log of its own, even if that one is still empty.
            self.state.takes.clear();
        }
        // The folder knows the show: scene, take, roll and take list. Format, frame rate and
        // track names belong to this cart, whose interface is open and whose timecode runs.
        let s = &self.state;
        let (rate, bits, fps) = (s.sample_rate, s.bit_depth, s.fps.clone());
        let names: Vec<String> = s.tracks.iter().map(|t| t.name.clone()).collect();
        self.read_show(std::path::Path::new(&updated.primary_dir));
        self.state.sample_rate = rate;
        self.state.bit_depth = bits;
        self.state.fps = fps;
        for (track, name) in self.state.tracks.iter_mut().zip(names) {
            track.name = name;
        }
        self.find_backup_copies();
        self.recovered_takes = self.recover_interrupted_takes();
        self.refresh_drives();
        // Scene, take, roll and take list may all be different now.
        self.bump_state_rev();
        Ok(updated)
    }

    /// The take log knows only the main file. Without the other one an edit after a restart
    /// would leave the backup copy with the old tags.
    pub(crate) fn find_backup_copies(&mut self) {
        let folders = self.recorder.storage_paths();
        let Some(backup) = folders.backup_dir else {
            return;
        };
        for t in &mut self.state.takes {
            if t.backup_path.is_none() {
                let backup = std::path::Path::new(&backup);
                let main = t.file_path.as_deref().map(std::path::Path::new);
                let same = main.and_then(|f| f.strip_prefix(&folders.primary_dir).ok());
                let begun = || t.moving.as_ref().and_then(|m| m.find(backup));
                t.backup_path = same
                    .map(|rel| backup.join(rel))
                    // Both drives can have a second part of one name, begun at different times.
                    .filter(|_| {
                        t.mirror_verified == Some(true) || first_stem(&t.filename).is_none()
                    })
                    .filter(|p| p.is_file())
                    .or_else(begun)
                    .map(|p| p.to_string_lossy().into_owned());
            }
        }
    }

    /// Update project sample rate / bit depth / frame rate. Refused while recording.
    pub fn set_audio_format(
        &mut self,
        sample_rate: u32,
        bit_depth: u16,
        fps: &str,
    ) -> Result<(), String> {
        if self.is_recording() {
            return Err("Live-Roll Lock: cannot change audio format while recording".into());
        }
        if !matches!(sample_rate, 44_100 | 48_000 | 96_000 | 192_000) {
            return Err(format!("Unsupported sample rate {sample_rate} Hz"));
        }
        if !matches!(bit_depth, 16 | 24 | 32) {
            return Err(format!("Unsupported bit depth {bit_depth}"));
        }
        if !is_valid_fps_label(fps) {
            return Err(format!("Unsupported frame rate '{fps}'"));
        }
        self.state.sample_rate = sample_rate;
        self.state.bit_depth = bit_depth;
        self.state.fps = fps.trim().to_owned();
        // A new frame rate sets the time of day from the computer clock again.
        self.clock.resync();
        let pdir = std::path::PathBuf::from(self.recorder.storage_paths().primary_dir);
        save_manifest_to_disk(&self.state, &pdir);
        self.refresh_drives();
        Ok(())
    }

    /// Update scene/take/roll/notes/wild from the UI. Roll/scene/take are locked while rolling.
    pub fn set_slate(
        &mut self,
        scene: Option<String>,
        take: Option<u32>,
        roll: Option<String>,
        notes: Option<String>,
        wild_armed: Option<bool>,
    ) -> Result<(), String> {
        let rolling = self.is_recording();
        let changes_identity = scene.as_deref().is_some_and(|s| s != self.state.scene)
            || take.is_some_and(|t| t.max(1) != self.state.take)
            || roll.as_deref().is_some_and(|r| r != self.state.roll)
            || wild_armed.is_some_and(|w| w != self.state.wild_armed);
        if rolling && changes_identity {
            return Err("Live-Roll Lock: scene/take/roll cannot change while recording".into());
        }
        if let Some(s) = scene {
            let s = s.trim();
            if !s.is_empty() {
                self.state.scene = s.to_owned();
            }
        }
        if let Some(t) = take {
            self.state.take = t.max(1);
        }
        if let Some(r) = roll {
            let r = r.trim();
            if !r.is_empty() && r != self.state.roll {
                let closed = std::mem::replace(&mut self.state.roll, r.to_owned());
                self.roll_closed(&closed);
            }
        }
        if let Some(n) = notes {
            self.state.notes = n;
        }
        if let Some(w) = wild_armed {
            self.state.wild_armed = w;
        }
        let pdir = std::path::PathBuf::from(self.recorder.storage_paths().primary_dir);
        save_manifest_to_disk(&self.state, &pdir);
        Ok(())
    }

    /// Apply the UI's arm/solo/PFL flags for all tracks at once. Arms are locked while rolling.
    pub fn sync_tracks(
        &mut self,
        armed: &[bool],
        solo: &[bool],
        pfl: &[bool],
    ) -> Result<(), String> {
        let arm_changed = self
            .state
            .tracks
            .iter()
            .zip(armed.iter())
            .any(|(t, &a)| !t.ltc_channel && t.armed != a);
        if self.is_recording() && arm_changed {
            return Err("Live-Roll Lock: cannot change track Arm while recording".into());
        }
        for (i, t) in self.state.tracks.iter_mut().enumerate() {
            if let Some(&a) = armed.get(i) {
                t.armed = a && !t.ltc_channel;
            }
            if let Some(&s) = solo.get(i) {
                t.solo = s;
            }
            if let Some(&p) = pfl.get(i) {
                t.pfl = p;
            }
        }
        self.refresh_drives();
        Ok(())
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

    /// The tone could not be started: say so, instead of showing it as active.
    fn check_tone(&mut self) {
        if let Some(why) = self.playback.tone_problem() {
            self.state.tone_active = false;
            self.tone.set_active(false);
            self.push_banner("WARNING", BANNER_TONE, &format!("NO 1 kHz TONE: {why}"));
            self.bump_state_rev();
        }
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

    pub fn start_record(&mut self) -> Result<&FullStateDto, String> {
        self.start_record_from(None)
    }

    /// `from`: the capture frame the take is about, already past. The pre-roll lies before it.
    pub(crate) fn start_record_from(&mut self, from: Option<u64>) -> Result<&FullStateDto, String> {
        if self.is_recording() {
            return Ok(&self.state);
        }
        if self.installing_update {
            return Err("An update is being installed".into());
        }
        // The take is about what is heard from now on, however long the drive takes to be ready.
        let pressed = from.unwrap_or_else(|| self.audio.live_dsp.abs_frames());
        if self.audio.opening {
            return Err("Audio interface is still opening — try again in a moment".into());
        }
        if !self.audio.live_active && !self.allow_offline_record {
            let msg =
                "NO AUDIO INPUT — select an interface in Settings → Audio Engine before rolling";
            self.push_banner("CRITICAL", BANNER_NO_INPUT, msg);
            return Err(msg.into());
        }
        if self.audio.live_active && self.audio.frames_captured() == 0 {
            return Err(
                "Audio interface has not delivered any audio yet — wait a moment and roll again"
                    .into(),
            );
        }
        self.clear_banner(BANNER_NO_INPUT);
        if let Some(err) = self
            .audio
            .telemetry()
            .stream_error
            .filter(|_| self.audio.live_active)
        {
            return Err(format!(
                "Audio input failed ({err}) — reselect the interface in Settings before recording"
            ));
        }
        if from.is_none() {
            self.auto_roll.begun_by_hand();
        }
        self.playback.stop_playback();
        self.meters.clear_clips(None);
        if self.state.tone_active && !self.state.hold_tone_on_rec {
            self.state.tone_active = false;
            self.tone.set_active(false);
            self.playback.stop_tone();
        }

        let live = self
            .audio
            .live_active
            .then_some((self.audio.active_channels, self.audio.active_sample_rate));
        self.update_tc();
        let params = build_start_params(&self.state, live, self.clock.utc_offset_secs());
        let sample_rate = params.sample_rate;
        let unpatched: Vec<String> = if live.is_some() {
            params
                .armed_tracks
                .iter()
                .filter(|t| t.3 >= self.audio.active_channels)
                .map(|t| t.1.clone())
                .collect()
        } else {
            Vec::new()
        };
        let feed = self.recorder.start(params)?;
        let rate = parse_frame_rate(&self.state.fps);

        // Of the sound before now that is in the take: lost samples, and its length.
        let (mut lost, mut head) = (0, Duration::ZERO);
        let (time_reference, pre_roll) = if live.is_some() {
            let pre = u64::from(self.state.pre_roll_secs);
            let now = self.audio.live_dsp.abs_frames();
            let ago = now.saturating_sub(pressed);
            let want = pre * u64::from(sample_rate) + ago;
            self.audio.live_dsp.set_frame_rate(rate);
            let Some(info) = self.audio.attach_record(feed, want) else {
                let _ = self.recorder.stop();
                return Err("Audio capture is not responding — reselect the interface".into());
            };
            lost = info.lost_frames * self.audio.active_channels as u64;
            head =
                Duration::from_secs_f64(info.preroll_frames as f64 / f64::from(sample_rate.max(1)));
            if pre > 0 && info.preroll_frames + u64::from(sample_rate) / 10 < want {
                let got = info.preroll_frames.saturating_sub(ago) as f64;
                let got = got / f64::from(sample_rate.max(1));
                self.push_banner(
                    "WARNING",
                    BANNER_PREROLL_SHORT,
                    &format!("PRE-ROLL SHORT: only {got:.1} s of {pre} s buffered (interface was just opened)"),
                );
            } else {
                self.clear_banner(BANNER_PREROLL_SHORT);
            }
            self.update_tc();
            let time = self.tc.take_started(info.start_abs_frame);
            (time, pressed.saturating_sub(info.start_abs_frame))
        } else {
            self.recorder.keep_feed(feed);
            let now_abs = self.audio.live_dsp.abs_frames();
            (self.tc.take_started(now_abs), 0)
        };
        self.recorder.set_start(time_reference, pre_roll);

        self.rec_live = live.is_some();
        self.rec_sample_rate = sample_rate;
        self.rec_drop_base = self
            .audio
            .health
            .dropped_samples
            .load(std::sync::atomic::Ordering::Relaxed)
            .saturating_sub(lost);
        self.rec_left_out_base = self
            .audio
            .health
            .left_out
            .load(std::sync::atomic::Ordering::Relaxed);
        let before = self.audio.health.restarts();
        let is_in_it = before.last.is_some_and(|t| t.elapsed() < head);
        self.restarts_base = before.count - u64::from(is_in_it);
        self.clear_banner(BANNER_AUDIO_RESTART);
        self.rec_start_tc = samples_to_tc_str(time_reference, rate, sample_rate);
        self.clear_banner(BANNER_TAKE_RECOVERED);
        self.clear_banner("SETTINGS");
        self.clear_banner(crate::system::power_watch::BANNER_POWER_CLOSED);
        self.forget_roll_news();
        self.open_journal();
        self.state.transport = UiTransportState::Recording;
        self.bump_state_rev();
        self.clear_banner("CLOSE_GUARD");
        self.clear_banner(BANNER_DROPOUT);
        self.clear_banner(BANNER_REC_FAIL);
        self.clear_banner(BANNER_BACKUP_FAIL);
        let now = std::time::Instant::now();
        self.console_log.begin(&self.state.tracks, now);
        self.warn_about_failed_drives();
        if unpatched.is_empty() {
            self.clear_banner(BANNER_UNPATCHED);
        } else {
            self.push_banner(
                "WARNING",
                BANNER_UNPATCHED,
                &format!(
                    "Recording silence on unpatched track(s): {}",
                    unpatched.join(", ")
                ),
            );
        }
        Ok(&self.state)
    }

    /// The rolling (or just finished) take as the take list shows it, before its length is known.
    fn take_entry(
        &self,
        file_path: String,
        backup_path: Option<String>,
        filename: String,
        track_count: usize,
    ) -> TakeDto {
        TakeDto {
            id: String::new(),
            scene: self.state.scene.clone(),
            take: self.state.take,
            roll: self.state.roll.clone(),
            tc_start: self.rec_start_tc.clone(),
            duration_secs: 0.0,
            duration_tc: format_duration_hms(0.0),
            track_count,
            circled: false,
            wild_track: self.state.wild_armed,
            false_take: false,
            notes: self.state.notes.clone(),
            filename,
            file_path: Some(file_path),
            verified: false,
            track_names: self
                .state
                .tracks
                .iter()
                .filter(|t| t.armed && !t.ltc_channel)
                .map(|t| t.name.clone())
                .collect(),
            sample_rate: Some(self.rec_sample_rate),
            sha256: None,
            // Decided by the read-back SHA-256 comparison in `take_verify` (never assumed).
            mirror_verified: None,
            backup_path,
            edit_owed: false,
            moving: None,
            new_name: None,
        }
    }

    /// Leave a description of the rolling take on the drive in case it is cut off.
    fn open_journal(&mut self) {
        let Some((file, backup, name, tracks)) = self.recorder.active_files() else {
            return;
        };
        if !self.recorder.main_is_open() {
            return; // It goes on the main drive, which is not working. The operator knows.
        }
        let take = self.take_entry(file, backup, name, tracks);
        let dir = std::path::PathBuf::from(self.recorder_primary_dir());
        let uid = self.recorder.active_uid().unwrap_or_default();
        match TakeJournal::begin(&dir, &take, uid) {
            Ok(j) => self.journal = Some(j),
            Err(e) => self.push_banner(
                "WARNING",
                BANNER_FOLDER,
                &format!("This take is recording, but could not be repaired automatically if the app stopped: {e}"),
            ),
        }
    }

    pub fn stop_record(&mut self) -> Result<&FullStateDto, String> {
        if !self.is_recording() {
            self.do_not_roll_again();
            return Ok(&self.state);
        }
        if self.rec_live {
            self.audio.detach_record();
        }
        let summary = self.recorder.stop();
        let recorded = match &summary {
            Ok(Some(s)) => s.frames_written,
            _ => 0,
        };
        self.update_tc();
        self.tc.take_ended(recorded);
        self.tc_saved_at = None;
        self.clear_banner(BANNER_LTC_LOST);
        self.clear_banner(BANNER_TC_DRIFT);
        self.clear_banner(BANNER_UNPATCHED);
        self.state.transport = UiTransportState::Idle;
        self.bump_state_rev();
        self.clear_banner("CLOSE_GUARD");
        let summary = match summary {
            Ok(Some(s)) => s,
            Ok(None) => {
                let msg = "Recorder was not running — no file was written for this take";
                self.push_banner("CRITICAL", BANNER_REC_FAIL, msg);
                return Err(msg.into());
            }
            Err(e) => {
                self.push_banner("CRITICAL", BANNER_REC_FAIL, &e);
                // Whatever reached the drive is still a take.
                drop(self.journal.take());
                self.recovered_takes = self.recover_interrupted_takes();
                return Err(e);
            }
        };

        let dropped = self
            .audio
            .health
            .dropped_samples
            .load(std::sync::atomic::Ordering::Relaxed)
            .saturating_sub(self.rec_drop_base);
        let wild = self.state.wild_armed;
        let mut notes = self.state.notes.clone();
        if let Some(n) = &summary.note {
            notes = join_notes(&notes, n);
        }
        if dropped > 0 {
            let msg = format!("AUDIO DROPOUT in this take: {}", self.loss(dropped));
            self.push_banner("CRITICAL", BANNER_DROPOUT, &msg);
            notes = join_notes(&notes, &msg);
        }
        if let Some(msg) = self.restarted() {
            notes = join_notes(&notes, &msg);
        }
        if let Some(msg) = self.console_log.end(std::time::Instant::now()) {
            notes = join_notes(&notes, &msg);
        }
        if self.tc.lost_in_take {
            let note = format!("{LTC_LOST_NOTE} ({} lost during take)", self.tc_name());
            notes = join_notes(&notes, &note);
        }
        if self.tc.jumped_in_take(0) {
            let note = format!(
                "TC JUMP: {} moved during take, file TC counts on",
                self.tc_name()
            );
            notes = join_notes(&notes, &note);
        } else if let Some(d) = self.tc.drift_in_take() {
            let note = format!(
                "TC DRIFT: at the end the timecode was {:.2} frames {} of this file ({:.0} ppm)",
                d.frames.abs(),
                if d.frames > 0.0 { "ahead" } else { "behind" },
                d.ppm.abs()
            );
            notes = join_notes(&notes, &note);
        }
        if let Some(ref e) = summary.primary_error {
            self.push_banner("CRITICAL", BANNER_REC_FAIL, e);
        }
        if let Some(ref e) = summary.backup_error {
            self.warn_about_backup(e);
        }

        let (parts, start) = (summary.parts, summary.time_reference);
        let entry = TakeDto {
            duration_secs: summary.duration_secs,
            duration_tc: format_duration_hms(summary.duration_secs),
            notes,
            verified: summary.verified,
            sample_rate: Some(summary.sample_rate),
            mirror_verified: summary.backup_failed.then_some(false),
            ..self.take_entry(
                summary.file_path,
                summary.backup_path,
                summary.filename,
                summary.track_count,
            )
        };
        let pdir = std::path::PathBuf::from(self.recorder.storage_paths().primary_dir);
        // Usually one. After a drive error, one for each file the take is in.
        let mut takes = match parts.is_empty() {
            true => vec![entry],
            false => entries(&entry, &parts, start, &self.state.fps),
        };
        for t in &mut takes {
            t.id = self.next_take_id();
            self.state.takes.insert(0, t.clone());
        }
        self.state.notes.clear();
        if !wild {
            self.state.take = self.state.take.saturating_add(1);
        }
        self.state.wild_armed = false;
        persist_takes(&takes, &self.state, &pdir);
        if let Some(j) = self.journal.take() {
            j.finish();
        }
        self.refresh_drives();
        Ok(&self.state)
    }

    pub fn mark_false_take(&mut self) -> Result<&FullStateDto, String> {
        if self.is_recording() {
            self.stop_record()?;
        }
        let current_take = self.state.take;
        let newest = self.state.takes.first().map(|t| t.id.clone());
        let all = newest.map_or(Vec::new(), |id| self.all_parts(&id));
        if let Some(latest) = self.state.takes.first_mut() {
            if !latest.false_take {
                latest.false_take = true;
                latest.circled = false;
                // Only reuse the take number if it is the one we just advanced past.
                if !latest.wild_track && latest.take + 1 == current_take && current_take > 1 {
                    self.state.take = latest.take;
                }
            }
        }
        // The newest one's files are written right away, those of its other parts after them.
        for t in self.state.takes.iter_mut().skip(1) {
            if all.contains(&t.id) && !t.false_take {
                (t.false_take, t.circled, t.edit_owed) = (true, false, true);
            }
        }
        let of_it = |t: &&TakeDto| all.contains(&t.id);
        let takes: Vec<TakeDto> = self.state.takes.iter().filter(of_it).cloned().collect();
        let pdir = std::path::PathBuf::from(self.recorder.storage_paths().primary_dir);
        persist_takes(&takes, &self.state, &pdir);
        Ok(&self.state)
    }

    pub fn step_scene(&mut self, mode: &str) -> Result<&FullStateDto, String> {
        if self.is_recording() {
            return Err("Live-Roll Lock: cannot change scene while recording".into());
        }
        match mode {
            "letter" => {
                self.state.scene = scene_step_letter(&self.state.scene);
                self.state.take = 1;
            }
            "number" => {
                self.state.scene = scene_step_number(&self.state.scene);
                self.state.take = 1;
            }
            "prev" => {
                let digits: String = self
                    .state
                    .scene
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(n) = digits.parse::<u32>() {
                    if n > 1 {
                        self.state.scene = (n - 1).to_string();
                        self.state.take = 1;
                    }
                }
            }
            other => return Err(format!("Unknown scene step '{other}'")),
        }
        let pdir = std::path::PathBuf::from(self.recorder.storage_paths().primary_dir);
        save_manifest_to_disk(&self.state, &pdir);
        Ok(&self.state)
    }

    pub fn set_track_arm(&mut self, index: usize, armed: bool) -> Result<&FullStateDto, String> {
        if self.is_recording() {
            return Err("Live-Roll Lock: cannot change track Arm while recording".into());
        }
        if let Some(track) = self.state.tracks.get_mut(index) {
            if track.ltc_channel {
                return Err("LTC input channel is excluded from recording".into());
            }
            let linked = track.stereo_linked_next;
            track.armed = armed;
            if linked {
                if let Some(next) = self.state.tracks.get_mut(index + 1) {
                    if !next.ltc_channel {
                        next.armed = armed;
                    }
                }
            }
        }
        self.refresh_drives();
        Ok(&self.state)
    }

    pub fn set_track_solo(&mut self, index: usize, additive: bool) -> &FullStateDto {
        let currently_solo = self.state.tracks.get(index).is_some_and(|t| t.solo);
        if !additive && self.state.monitor.solo_mode == "EXCLUSIVE" {
            for t in &mut self.state.tracks {
                t.solo = false;
            }
        }
        if let Some(track) = self.state.tracks.get_mut(index) {
            let next_val = !currently_solo;
            let linked = track.stereo_linked_next;
            track.solo = next_val;
            if linked {
                if let Some(next) = self.state.tracks.get_mut(index + 1) {
                    next.solo = next_val;
                }
            }
        }
        &self.state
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

    /// A drive that let the rolling take down.
    fn warn_about_failed_drives(&mut self) {
        let Some(status) = self.recorder.active_status() else {
            return;
        };
        if let Some(e) = status.primary_error() {
            self.push_banner("CRITICAL", BANNER_REC_FAIL, &e);
        }
        if let Some(e) = status.backup_error() {
            self.warn_about_backup(&e);
        }
    }

    /// The take log is only a list, but losing it silently would be bad.
    fn warn_about_saving(&mut self) {
        match save_error() {
            Some(e) => self.push_banner(
                "WARNING",
                BANNER_TAKE_LOG,
                &format!("TAKE LOG NOT SAVED: {e}. The recordings themselves are not affected"),
            ),
            None => self.clear_banner(BANNER_TAKE_LOG),
        }
    }

    /// Of one track, or of all.
    pub fn clear_clips(&mut self, channel: Option<usize>) {
        self.meters.clear_clips(channel);
    }

    pub fn set_meter_ballistics(&mut self, decay_db_per_sec: f32, peak_hold_secs: f32) {
        self.meters.set_ballistics(decay_db_per_sec, peak_hold_secs);
    }

    fn loss(&self, dropped: u64) -> String {
        let left_out = &self.audio.health.left_out;
        let hole = left_out.load(std::sync::atomic::Ordering::Relaxed);
        let hole = self.dropped_ms(hole.saturating_sub(self.rec_left_out_base));
        let ms = self.dropped_ms(dropped);
        if hole == 0 {
            return format!("~{ms} ms lost, replaced with silence");
        }
        let secs = hole / 1000;
        format!("~{ms} ms lost. A pause of {secs} s is left out: the sound after it stands {secs} s too early in the file")
    }

    fn dropped_ms(&self, samples: u64) -> u64 {
        let channels = self.audio.active_channels.max(1) as u64;
        samples / channels * 1000 / u64::from(self.rec_sample_rate.max(1))
    }

    /// Since the last take began. A restart can be over before anyone has read why.
    fn restarted(&self) -> Option<String> {
        let InputRestarts { count, why, .. } = self.audio.health.restarts();
        let times = count.saturating_sub(self.restarts_base);
        (times > 0).then(|| format!("AUDIO INPUT RESTARTED {times} x (last time: {why})"))
    }

    /// The driver says one sample rate and the interface runs at another one.
    fn warn_about_the_rate(&mut self) {
        let runs_at = &self.audio.health.runs_at;
        match runs_at.load(std::sync::atomic::Ordering::Relaxed) {
            hz if hz > 0 && self.audio.live_active => {
                let said = self.audio.active_sample_rate;
                self.push_banner(
                    "CRITICAL",
                    BANNER_AUDIO_RATE,
                    &format!("WRONG SAMPLE RATE: the interface runs at about {hz} Hz, its driver says {said} Hz. Pitch and length of recordings are wrong. Set {said} Hz in the driver's panel and in Windows, then select the interface again"),
                );
            }
            _ => self.clear_banner(BANNER_AUDIO_RATE),
        }
    }

    /// Raise/clear backend health banners from live telemetry.
    fn update_health_banners(&mut self, stream_error: Option<String>, dropped_total: u64) {
        match stream_error.filter(|_| self.audio.live_active) {
            Some(e) => {
                let msg = if self.is_recording() {
                    format!("AUDIO INPUT LOST WHILE RECORDING: {e}")
                } else {
                    format!("Audio input error: {e} — reselect the interface")
                };
                self.push_banner("CRITICAL", BANNER_AUDIO_DEVICE, &msg);
            }
            None => self.clear_banner(BANNER_AUDIO_DEVICE),
        }
        self.warn_about_the_rate();
        let fault = self.audio.health.side_fault();
        match fault.filter(|_| self.audio.live_active) {
            Some(what) => self.push_banner(
                "CRITICAL",
                BANNER_SIDE_FAULT,
                &format!("A FAULT INSIDE THE RECORDER: {what}. Recording goes on, and it is tried again by itself"),
            ),
            None => self.clear_banner(BANNER_SIDE_FAULT),
        }
        if let Some(msg) = self.restarted() {
            self.push_banner("WARNING", BANNER_AUDIO_RESTART, &msg);
        }
        if self.audio.live_active && self.audio.frames_captured() > 0 {
            self.clear_banner(BANNER_AUDIO_OPEN);
            self.clear_banner(BANNER_NO_INPUT);
        }
        if self.is_recording() {
            let dropped = dropped_total.saturating_sub(self.rec_drop_base);
            if dropped > 0 {
                self.push_banner(
                    "CRITICAL",
                    BANNER_DROPOUT,
                    &format!("AUDIO DROPOUT IN THIS TAKE: {}", self.loss(dropped)),
                );
            }
            self.warn_about_failed_drives();
        }
        // The drive has caught up: closing works again.
        let guarded = self.state.banners.iter().any(|b| b.code == "CLOSE_GUARD");
        if guarded && !self.is_recording() && !self.recorder.must_stay_open() {
            self.clear_banner("CLOSE_GUARD");
            self.bump_state_rev();
        }
        self.warn_about_slow_drives();
        self.warn_about_saving();
        match self.always_record.alert() {
            Some(e) => self.push_banner("CRITICAL", BANNER_ALWAYS_RECORD, &e),
            None => self.clear_banner(BANNER_ALWAYS_RECORD),
        }
    }

    pub fn tick_meters(&mut self) -> MeterFrameDto {
        self.frame_counter += 1;
        let telemetry = self.audio.live_active.then(|| self.audio.telemetry());
        let reading = self.update_tc();
        self.publish_tc(&reading);
        self.publish_monitor();
        self.check_tone();

        let (dpc_peak, dpc_p99, dpc_sev) = telemetry
            .as_ref()
            .map(|t| (t.dpc_peak_us, t.dpc_p99_us, t.dpc_severity))
            .unwrap_or((0, 0, "NONE"));
        self.state.dpc_peak_us = u64::from(dpc_peak);
        self.state.dpc_p99_us = u64::from(dpc_p99);
        self.state.dpc_severity = dpc_sev.into();

        let (stream_error, dropped_total) = telemetry
            .as_ref()
            .map(|t| (t.stream_error.clone(), t.dropped_samples))
            .unwrap_or((None, 0));
        self.update_health_banners(stream_error, dropped_total);

        let mut frame = self
            .meters
            .tick(&self.state.tracks, &self.audio, reading.timecode);
        frame.frames_recorded = self
            .recorder
            .active_status()
            .map(|s| s.frames_written())
            .unwrap_or(0);
        frame.rec_sample_rate = self.rec_sample_rate;
        frame.dpc_peak_us = self.state.dpc_peak_us;
        frame.dpc_p99_us = self.state.dpc_p99_us;
        frame.dpc_severity = self.state.dpc_severity.clone();
        frame.tc_source = reading.source;
        frame.tc_locked = reading.locked;
        frame.tc_status = reading.status.to_owned();
        frame.user_bits = self.state.user_bits.clone();
        frame.banners = self.state.banners.clone();
        frame.state_rev = self.state_rev;
        frame
    }

    pub fn push_banner(&mut self, severity: &str, code: &str, message: &str) {
        if let Some(b) = self.state.banners.iter_mut().find(|b| b.code == code) {
            b.severity = severity.into();
            b.message = message.into();
            return;
        }
        self.state.banners.push(BannerDto {
            id: format!("b-{code}"),
            severity: severity.into(),
            code: code.into(),
            message: message.into(),
        });
    }

    /// BEXT TimeReference (samples since midnight) of absolute capture frame `abs`, from the
    /// cart's master timecode clock.
    pub fn capture_time_reference(&mut self, abs: u64) -> u64 {
        self.update_tc();
        self.tc.position_at(abs)
    }

    pub fn clear_banner(&mut self, code: &str) {
        self.state.banners.retain(|b| b.code != code);
    }
}

#[cfg(test)]
#[path = "show_folder_tests.rs"]
mod show_folder_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::report_bridge::{export_roll_report, run_cart_preflight};

    #[test]
    fn a_fault_beside_the_take_is_on_the_screen_while_it_lasts() {
        let mut e = DesktopEngine::new();
        e.audio.live_active = true;
        let told = |e: &mut DesktopEngine| {
            e.update_health_banners(None, 0);
            let of = |b: &&BannerDto| b.code == BANNER_SIDE_FAULT;
            e.state.banners.iter().find(of).map(|b| b.message.clone())
        };
        assert_eq!(told(&mut e), None);
        let what = Some("the headphones".to_owned());
        e.audio.health.tell_side_fault(what);
        assert!(told(&mut e).is_some_and(|m| m.contains("the headphones")));
        e.audio.health.tell_side_fault(None);
        assert_eq!(told(&mut e), None);
    }

    fn temp_engine(tag: &str) -> (DesktopEngine, std::path::PathBuf) {
        let mut eng = DesktopEngine::new();
        let tmp = std::env::temp_dir().join(format!("rr-desk-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        assert!(eng
            .set_storage_paths(tmp.display().to_string(), None)
            .is_ok());
        eng.allow_offline_record = true;
        (eng, tmp)
    }

    /// The keys of one window start and stop the take, and every other window has to show it.
    #[test]
    fn every_window_hears_of_rec_and_stop() {
        let mut eng = DesktopEngine::new();
        eng.allow_offline_record = true;
        let mut before = eng.state_rev;
        eng.start_record().expect("roll");
        assert_ne!(eng.state_rev, before, "REC");
        before = eng.state_rev;
        eng.stop_record().expect("stop");
        assert_ne!(eng.state_rev, before, "STOP");
    }

    #[test]
    fn no_take_starts_while_the_installer_takes_over() {
        let (mut eng, tmp) = temp_engine("update");
        eng.installing_update = true;
        assert!(eng.start_record().is_err());
        assert!(eng.check_ui_close().is_ok(), "the app still has to close");
        // Windows was told no: everything goes on.
        eng.installing_update = false;
        assert!(eng.start_record().is_ok());
        assert!(eng.stop_record().is_ok());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_restart_of_the_input_stays_on_the_screen_and_in_the_notes() {
        let (mut eng, tmp) = temp_engine("restart");
        let shown = |eng: &DesktopEngine| {
            let mut banners = eng.state.banners.iter();
            banners.any(|b| b.code == BANNER_AUDIO_RESTART)
        };
        let restart = |eng: &DesktopEngine| {
            let mut now = eng.audio.health.restarts.lock().expect("restarts");
            (now.count, now.why) = (3, "out of step".into());
        };
        eng.start_record().expect("roll");
        eng.tick_meters();
        assert!(!shown(&eng));
        restart(&eng);
        eng.tick_meters();
        assert!(shown(&eng));
        let take = eng.stop_record().expect("stop");
        assert!(format!("{take:?}").contains("RESTARTED 3 x (last time: out of step)"));
        eng.start_record().expect("roll");
        eng.tick_meters();
        assert!(!shown(&eng), "the next take is whole");
        eng.stop_record().expect("stop");
        let take = format!("{:?}", eng.state.takes.first());
        assert!(!take.contains("RESTARTED"), "{take}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_wrong_sample_rate_is_shown_until_it_is_right() {
        let mut eng = DesktopEngine::new();
        eng.audio.live_active = true;
        for (runs_at, shown) in [(44_100, true), (0, false)] {
            let health = &eng.audio.health;
            health
                .runs_at
                .store(runs_at, std::sync::atomic::Ordering::Relaxed);
            eng.tick_meters();
            let mut banners = eng.state.banners.iter();
            let is_shown =
                banners.any(|b| b.code == BANNER_AUDIO_RATE && b.message.contains("44100"));
            assert_eq!(is_shown, shown);
        }
        eng.audio.live_active = false;
    }

    #[test]
    fn takes_and_tone_follow_the_output_that_is_on() {
        let mut eng = DesktopEngine::new();
        eng.audio.active_output_id = "Laptop".into();
        if let Ok(mut m) = eng.audio_out.mixer.lock() {
            m.state.selected_device_id = Some("out:Dante".into());
        }
        assert_eq!(eng.prepare_playback().map(|p| p.1), Ok("Laptop".into()));
        if let Ok(mut m) = eng.audio_out.mixer.lock() {
            m.state.enabled = true;
        }
        assert_eq!(eng.prepare_playback().map(|p| p.1), Ok("Dante".into()));
    }

    #[test]
    fn refuses_to_roll_without_an_audio_input() {
        let mut eng = DesktopEngine::new();
        let err = eng.start_record().expect_err("must refuse");
        assert!(err.contains("NO AUDIO INPUT"), "{err}");
        assert_eq!(eng.state.transport, UiTransportState::Idle);
        assert!(eng.state.banners.iter().any(|b| b.code == BANNER_NO_INPUT));
    }

    #[test]
    fn another_recording_folder_shows_its_own_takes() {
        let (mut eng, tmp) = temp_engine("folder-a");
        eng.state.takes.insert(0, crate::cart::seed::test_take());
        let (rev, other) = (eng.state_rev, tmp.with_extension("b"));
        assert!(eng
            .set_storage_paths(other.display().to_string(), None)
            .is_ok());
        assert!(eng.state.takes.is_empty(), "takes of the other folder");
        assert_ne!(eng.state_rev, rev, "the screen is not told");
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::remove_dir_all(&other);
    }

    #[test]
    fn fresh_engine_has_no_fake_takes_or_telemetry() {
        let (eng, tmp) = temp_engine("fresh");
        assert!(eng.state.takes.is_empty(), "no seeded demo takes");
        assert_eq!(eng.state.dpc_peak_us, 0);
        assert!(!eng.state.tc_locked, "no LTC lock without an LTC signal");
        assert!(eng.state.tc_source.starts_with("TOD"));
        assert!(eng
            .state
            .drives
            .iter()
            .all(|d| d.remaining_hhmm != "48h 00m"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn record_stop_writes_real_bwf_wav_with_slate_from_ui() {
        let (mut eng, tmp) = temp_engine("rec");
        eng.set_meter_ballistics(150.0, 2.0);
        assert!((eng.meters.decay_db_per_sec() - 120.0).abs() < 0.01);
        assert!(eng
            .set_slate(
                Some("42B".into()),
                Some(7),
                Some("A003".into()),
                Some("n".into()),
                None
            )
            .is_ok());
        let mut armed = vec![false; eng.state.tracks.len()];
        armed[0] = true;
        armed[2] = true;
        let solo = vec![false; eng.state.tracks.len()];
        assert!(eng.sync_tracks(&armed, &solo, &solo).is_ok());

        assert!(eng.start_record().is_ok());
        eng.recorder.try_push_frames(vec![0.0_f32; 2 * 4_800]);
        assert!(eng.set_track_arm(0, false).is_err());
        assert!(
            eng.sync_tracks(&solo, &solo, &solo).is_err(),
            "arm locked while rolling"
        );
        assert!(eng
            .set_slate(Some("99".into()), None, None, None, None)
            .is_err());
        assert!(eng.set_audio_format(96_000, 24, "25").is_err());
        assert!(eng.check_ui_close().is_err());
        for _ in 0..3 {
            let frame = eng.tick_meters();
            assert_eq!(frame.peaks_dbfs.len(), DEFAULT_TRACK_COUNT);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(eng.stop_record().is_ok());
        assert_eq!(eng.state.take, 8);
        let t = &eng.state.takes[0];
        assert_eq!(
            (t.scene.as_str(), t.take, t.roll.as_str()),
            ("42B", 7, "A003")
        );
        assert_eq!(t.track_count, 2);
        assert!(t.filename.starts_with("42B_T07"));
        let fp = t.file_path.clone().unwrap_or_default();
        assert!(fp.contains("A003"), "roll folder from UI slate: {fp}");
        let meta = rr_bwf::read_metadata(&fp).expect("valid BWF");
        assert_eq!(meta.format.channels, 2);
        let tr = meta.bext.map(|b| b.time_reference).unwrap_or(0);
        assert!(tr > 0, "TimeReference must be set from the real clock");
        assert!(eng.mark_false_take().is_ok());
        assert_eq!(eng.state.take, 7);
        assert!(eng.state.takes[0].false_take);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn refuses_record_with_nothing_armed_and_stays_idle() {
        let (mut eng, tmp) = temp_engine("noarm");
        let none = vec![false; eng.state.tracks.len()];
        assert!(eng.sync_tracks(&none, &none, &none).is_ok());
        assert!(eng.start_record().is_err());
        assert_eq!(eng.state.transport, UiTransportState::Idle);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rejects_invalid_audio_format() {
        let mut eng = DesktopEngine::new();
        assert!(eng.set_audio_format(22_050, 24, "25").is_err());
        assert!(eng.set_audio_format(48_000, 20, "25").is_err());
        assert!(eng.set_audio_format(48_000, 24, "59.94").is_err());
        assert!(eng.set_audio_format(96_000, 32, "29.97 DF").is_ok());
        assert_eq!(eng.state.fps, "29.97 DF");
    }

    #[test]
    fn reports_and_preflight_execute_against_real_crates() {
        let eng = DesktopEngine::new();
        for fmt in ["pdf", "csv", "ale", "rpp"] {
            let res = export_roll_report(&eng.state, fmt);
            assert!(res.is_ok(), "format {fmt} failed: {res:?}");
        }
        let pf = run_cart_preflight(
            &eng.state,
            vec![std::env::temp_dir()],
            crate::script::report_bridge::LiveAudioFacts::default(),
        );
        assert!(!pf.items.is_empty());
        // No interface open: the buffer advisor must not claim a pass.
        assert!(pf
            .items
            .iter()
            .any(|i| i.id == "asio_buffer_advisor"
                && i.status == rr_diagnostics::CheckStatus::Unknown));
    }
}
