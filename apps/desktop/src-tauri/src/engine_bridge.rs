//! Cart state machine bridging Tauri commands to live `cpal` I/O, Poly BWF disk recording,
//! real WAV/tone playback, and Rust workspace crates.

use rr_core::{ToneConfig, ToneGenerator};
use rr_storage::{scene_step_letter, scene_step_number};

use crate::always_record_bridge::AlwaysRecordEngine;
use crate::audio_io::LiveAudioSession;
use crate::audio_output::LiveAudioOutput;
use crate::live_monitor_dsp::LiveMonitorDsp;
use crate::meter_engine::MeterProcessor;
use crate::persistence_bridge::{load_session_from_disk, persist_take_and_manifest, save_manifest_to_disk};
use crate::playback_bridge::{AudioPlaybackEngine, PlaybackStatusDto};
use crate::recorder_bridge::{build_start_params, DiskRecorder, StoragePathsDto};
use crate::seed::{
    build_default_monitor, build_default_tracks, build_seed_takes, DEFAULT_TRACK_COUNT,
};
use crate::types::{BannerDto, FullStateDto, MeterFrameDto, TakeDto, UiTransportState};

pub struct DesktopEngine {
    pub state: FullStateDto,
    pub audio: LiveAudioSession,
    pub audio_out: LiveAudioOutput,
    pub recorder: DiskRecorder,
    pub playback: AudioPlaybackEngine,
    pub always_record: AlwaysRecordEngine,
    pub monitor_dsp: LiveMonitorDsp,
    meters: MeterProcessor,
    tone: ToneGenerator,
    frame_counter: u64,
    rec_start_frame: u64,
    rec_start_tc: String,
    next_take_seq: u64,
}

impl Default for DesktopEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopEngine {
    pub fn new() -> Self {
        let (bus_tx, bus_rx) = crossbeam_channel::bounded::<(Vec<f32>, usize)>(16);
        let recorder = DiskRecorder::new();
        let takes = build_seed_takes();
        let drives = recorder.build_drive_dtos(takes.len());
        let mut engine = Self {
            state: FullStateDto {
                project: "UNTITLED_SHOW".into(),
                roll: "S001".into(),
                scene: "12A".into(),
                take: 4,
                notes: String::new(),
                fps: "23.976".into(),
                sample_rate: 48_000,
                bit_depth: 24,
                pre_roll_secs: 5,
                transport: UiTransportState::Idle,
                timecode: "01:23:45:00".into(),
                tc_source: "LTC CH16".into(),
                tc_locked: true,
                tone_active: false,
                hold_tone_on_rec: false,
                wild_armed: false,
                prep_mode: false,
                drives,
                tracks: build_default_tracks(DEFAULT_TRACK_COUNT),
                takes,
                monitor: build_default_monitor(),
                banners: Vec::new(),
                dpc_peak_us: 142,
                dpc_p99_us: 198,
                dpc_severity: "GREEN".into(),
            },
            audio: { let a = LiveAudioSession::new(64); a.set_bus_monitor_tx(Some(bus_tx)); a },
            audio_out: { let mut o = LiveAudioOutput::new(DEFAULT_TRACK_COUNT); o.set_live_rx(bus_rx); o },
            recorder,
            playback: AudioPlaybackEngine::new(),
            always_record: AlwaysRecordEngine::new(),
            monitor_dsp: LiveMonitorDsp::new(DEFAULT_TRACK_COUNT),
            meters: MeterProcessor::new(DEFAULT_TRACK_COUNT),
            tone: ToneGenerator::new(48_000, ToneConfig::default()),
            frame_counter: 120_600,
            rec_start_frame: 0,
            rec_start_tc: "01:23:45:00".into(),
            next_take_seq: 4,
        };
        let pdir = std::path::PathBuf::from(engine.recorder.storage_paths().primary_dir);
        load_session_from_disk(&mut engine.state, &pdir);
        engine
    }

    pub fn get_storage_paths(&self) -> StoragePathsDto {
        self.recorder.storage_paths()
    }

    pub fn set_storage_paths(
        &mut self,
        primary_dir: String,
        backup_dir: Option<String>,
    ) -> Result<StoragePathsDto, String> {
        let updated = self.recorder.set_storage_paths(primary_dir, backup_dir)?;
        load_session_from_disk(&mut self.state, std::path::Path::new(&updated.primary_dir));
        self.state.drives = self.recorder.build_drive_dtos(self.state.takes.len());
        Ok(updated)
    }

    pub fn toggle_tone(&mut self) -> &FullStateDto {
        self.state.tone_active = !self.state.tone_active;
        self.tone.set_active(self.state.tone_active);
        self.playback
            .set_tone_active(self.state.tone_active, &self.audio.active_output_id);
        &self.state
    }

    pub fn play_take(
        &mut self,
        file_path: &str,
        offset_secs: f64,
        solo_track: Option<usize>,
    ) -> Result<PlaybackStatusDto, String> {
        if self.state.transport == UiTransportState::Recording {
            return Err("Capture Always Wins: playback is blocked while recording".into());
        }
        self.playback.play_take(
            file_path,
            offset_secs,
            &self.audio.active_output_id,
            solo_track,
        )
    }

    pub fn stop_playback(&mut self) {
        self.playback.stop_playback();
    }

    pub fn start_record(&mut self) -> Result<&FullStateDto, String> {
        if self.state.transport == UiTransportState::Recording {
            return Ok(&self.state);
        }
        self.playback.stop_playback();
        self.meters.clear_clips();
        if self.state.tone_active && !self.state.hold_tone_on_rec {
            self.state.tone_active = false;
            self.tone.set_active(false);
            self.playback.stop_tone();
        }
        let params = build_start_params(
            &self.state,
            self.audio.live_active,
            self.audio.active_channels,
            self.audio.active_sample_rate,
        );
        let sink_tx = self.recorder.start(params)?;
        if self.audio.live_active {
            if self.state.pre_roll_secs > 0 {
                let (pre_buf, _, _) = self.audio.live_dsp.snapshot_last_secs(u32::from(self.state.pre_roll_secs));
                for chunk in pre_buf.chunks(4096) {
                    let _ = sink_tx.try_send(chunk.to_vec());
                }
            }
            self.audio.set_record_sink(Some(sink_tx));
        }
        self.state.transport = UiTransportState::Recording;
        self.rec_start_frame = self.frame_counter;
        self.rec_start_tc = self.state.timecode.clone();
        self.clear_banner("CLOSE_GUARD");
        Ok(&self.state)
    }

    pub fn stop_record(&mut self) -> Result<&FullStateDto, String> {
        if self.state.transport != UiTransportState::Recording {
            return Ok(&self.state);
        }
        self.audio.set_record_sink(None);
        let disk_summary = self.recorder.stop()?;
        let fallback_dur = self
            .frame_counter
            .saturating_sub(self.rec_start_frame)
            .max(24) as f64
            / 24.0;
        let armed_names: Vec<String> = self
            .state
            .tracks
            .iter()
            .filter(|t| t.armed && !t.ltc_channel)
            .map(|t| t.name.clone())
            .collect();
        let wild = self.state.wild_armed;
        let take_num = self.state.take;
        let suffix = if wild { "_WILD" } else { "" };
        let default_fname = format!("{}{}_T{:02}.WAV", self.state.scene, suffix, take_num);

        let (filename, file_path, dur_secs, track_count, verified) = match disk_summary {
            Some(s) => (
                s.filename,
                Some(s.file_path),
                if s.duration_secs > 0.01 {
                    s.duration_secs
                } else {
                    fallback_dur
                },
                s.track_count,
                s.verified,
            ),
            None => (default_fname, None, fallback_dur, armed_names.len(), false),
        };

        let entry = TakeDto {
            id: format!("tk-{:04}", self.next_take_seq),
            scene: self.state.scene.clone(),
            take: take_num,
            roll: self.state.roll.clone(),
            tc_start: self.rec_start_tc.clone(),
            duration_secs: dur_secs,
            duration_tc: format_secs_tc(dur_secs),
            track_count,
            circled: false,
            wild_track: wild,
            false_take: false,
            notes: self.state.notes.clone(),
            filename,
            file_path,
            verified,
            track_names: armed_names,
        };
        self.next_take_seq += 1;
        let pdir = std::path::PathBuf::from(self.recorder.storage_paths().primary_dir);
        persist_take_and_manifest(&entry, &self.state, &pdir);
        self.state.takes.insert(0, entry);
        self.state.drives = self.recorder.build_drive_dtos(self.state.takes.len());
        self.state.transport = UiTransportState::Idle;
        self.state.notes.clear();
        if !wild {
            self.state.take = self.state.take.saturating_add(1);
        }
        self.state.wild_armed = false;
        self.clear_banner("CLOSE_GUARD");
        Ok(&self.state)
    }

    pub fn mark_false_take(&mut self) -> Result<&FullStateDto, String> {
        if self.state.transport == UiTransportState::Recording {
            self.stop_record()?;
        }
        if let Some(latest) = self.state.takes.first_mut() {
            if !latest.false_take {
                latest.false_take = true;
                latest.circled = false;
                if self.state.take > 1 && !latest.wild_track {
                    self.state.take -= 1;
                }
            }
        }
        Ok(&self.state)
    }

    pub fn step_scene(&mut self, mode: &str) -> &FullStateDto {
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
            _ => {}
        }
        let pdir = std::path::PathBuf::from(self.recorder.storage_paths().primary_dir);
        save_manifest_to_disk(&self.state, &pdir);
        &self.state
    }

    pub fn set_track_arm(&mut self, index: usize, armed: bool) -> Result<&FullStateDto, String> {
        if self.state.transport == UiTransportState::Recording {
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
        if self.state.transport == UiTransportState::Recording {
            let msg = "RECORDING ACTIVE — STOP BEFORE CLOSING";
            self.push_banner("CRITICAL", "CLOSE_GUARD", msg);
            return Err(msg.into());
        }
        Ok(())
    }

    pub fn clear_all_clips(&mut self) {
        self.meters.clear_clips();
    }

    pub fn set_meter_ballistics(&mut self, decay_db_per_sec: f32, peak_hold_secs: f32) {
        self.meters.set_ballistics(decay_db_per_sec, peak_hold_secs);
    }

    pub fn tick_meters(&mut self) -> MeterFrameDto {
        self.frame_counter += 1;
        let tc = format_frames_tc(self.frame_counter / 2);
        self.state.timecode = tc.clone();
        let (frame, virtual_chunk) = self.meters.tick(
            &self.state.tracks,
            &self.audio,
            self.state.transport,
            self.state.tone_active,
            self.state.sample_rate,
            self.frame_counter,
            self.rec_start_frame,
            tc,
        );
        if let Some(buf) = virtual_chunk {
            self.recorder.try_push_frames(buf);
        }
        frame
    }

    pub fn push_banner(&mut self, severity: &str, code: &str, message: &str) {
        self.clear_banner(code);
        self.state.banners.push(BannerDto {
            id: format!("b-{code}"),
            severity: severity.into(),
            code: code.into(),
            message: message.into(),
        });
    }

    pub fn clear_banner(&mut self, code: &str) {
        self.state.banners.retain(|b| b.code != code);
    }
}

fn format_frames_tc(total_frames: u64) -> String {
    let ff = total_frames % 24;
    let total_secs = total_frames / 24;
    format!(
        "{:02}:{:02}:{:02}:{ff:02}",
        (total_secs / 3600) % 24,
        (total_secs / 60) % 60,
        total_secs % 60
    )
}

fn format_secs_tc(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report_bridge::{export_roll_report, run_cart_preflight};

    #[test]
    fn record_stop_writes_real_bwf_wav_and_false_take_decrements() {
        let mut eng = DesktopEngine::new();
        assert!((eng.meters.decay_db_per_sec() - 54.0).abs() < 0.01);
        assert!((eng.meters.hold_secs() - 1.5).abs() < 0.01);
        eng.set_meter_ballistics(150.0, 2.0);
        assert!((eng.meters.decay_db_per_sec() - 120.0).abs() < 0.01);

        let tmp = std::env::temp_dir().join(format!("rr-desk-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        assert!(eng
            .set_storage_paths(tmp.display().to_string(), None)
            .is_ok());
        assert_eq!(eng.state.take, 4);
        assert!(eng.start_record().is_ok());
        assert!(eng.set_track_arm(0, false).is_err());
        assert!(eng.check_ui_close().is_err());
        for _ in 0..3 {
            let frame = eng.tick_meters();
            assert_eq!(frame.peaks_dbfs.len(), DEFAULT_TRACK_COUNT);
        }
        assert!(eng.stop_record().is_ok());
        assert_eq!(eng.state.take, 5);
        let fp = eng.state.takes[0].file_path.clone().unwrap_or_default();
        assert!(
            std::path::Path::new(&fp).exists(),
            "WAV file should exist: {fp}"
        );
        let meta = rr_bwf::read_metadata(&fp);
        assert!(
            meta.is_ok(),
            "Recorded file must parse as valid BWF: {meta:?}"
        );
        assert!(eng.mark_false_take().is_ok());
        assert_eq!(eng.state.take, 4);
        assert!(eng.state.takes[0].false_take);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn reports_and_preflight_execute_against_real_crates() {
        let eng = DesktopEngine::new();
        for fmt in ["pdf", "csv", "ale", "rpp"] {
            let res = export_roll_report(&eng.state, fmt);
            assert!(res.is_ok(), "format {fmt} failed: {res:?}");
            assert!(res.map(|r| r.byte_len > 20).unwrap_or(false));
        }
        assert!(!run_cart_preflight(&eng.state).items.is_empty());
    }
}
