//! Virtual-signal-backed cart state machine bridging Tauri commands to Rust workspace crates.

use std::time::Instant;

use rr_core::{linear_to_dbfs, ToneConfig, ToneGenerator, CLIP_THRESHOLD_DBFS};
use rr_storage::{scene_step_letter, scene_step_number};

use crate::audio_io::{LiveAudioSession, VIRTUAL_DEVICE_ID};
use crate::seed::{
    build_default_drives, build_default_monitor, build_default_tracks, build_seed_takes,
    DEFAULT_TRACK_COUNT,
};
use crate::types::{BannerDto, FullStateDto, MeterFrameDto, TakeDto, UiTransportState};

pub struct DesktopEngine {
    pub state: FullStateDto,
    pub audio: LiveAudioSession,
    meter_peaks: Vec<f32>,
    meter_rms: Vec<f32>,
    meter_holds: Vec<f32>,
    meter_hold_timers: Vec<f32>,
    meter_clips: Vec<bool>,
    meter_decay_db_per_sec: f32,
    meter_hold_secs: f32,
    last_tick: Instant,
    tone: ToneGenerator,
    phase: f64,
    frame_counter: u64,
    rec_start_frame: u64,
    rec_start_tc: String,
    next_take_seq: u64,
    interleaved_buf: Vec<f32>,
    bases_buf: Vec<f32>,
}

impl Default for DesktopEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopEngine {
    pub fn new() -> Self {
        Self {
            state: FullStateDto {
                project: "NORTH_STAR".into(),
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
                drives: build_default_drives(),
                tracks: build_default_tracks(DEFAULT_TRACK_COUNT),
                takes: build_seed_takes(),
                monitor: build_default_monitor(),
                banners: Vec::new(),
                dpc_peak_us: 142,
                dpc_p99_us: 198,
                dpc_severity: "GREEN".into(),
            },
            audio: LiveAudioSession::new(DEFAULT_TRACK_COUNT),
            meter_peaks: vec![-60.0; DEFAULT_TRACK_COUNT],
            meter_rms: vec![-64.0; DEFAULT_TRACK_COUNT],
            meter_holds: vec![-60.0; DEFAULT_TRACK_COUNT],
            meter_hold_timers: vec![0.0; DEFAULT_TRACK_COUNT],
            meter_clips: vec![false; DEFAULT_TRACK_COUNT],
            meter_decay_db_per_sec: 24.0,
            meter_hold_secs: 2.0,
            last_tick: Instant::now(),
            tone: ToneGenerator::new(48_000, ToneConfig::default()),
            phase: 0.0,
            frame_counter: 120_600,
            rec_start_frame: 0,
            rec_start_tc: "01:23:45:00".into(),
            next_take_seq: 4,
            interleaved_buf: vec![0.0_f32; 32 * DEFAULT_TRACK_COUNT],
            bases_buf: vec![0.0_f32; DEFAULT_TRACK_COUNT],
        }
    }

    pub fn start_record(&mut self) -> Result<&FullStateDto, String> {
        if self.state.transport == UiTransportState::Recording {
            return Ok(&self.state);
        }
        self.meter_clips.fill(false);
        if self.state.tone_active && !self.state.hold_tone_on_rec {
            self.state.tone_active = false;
            self.tone.set_active(false);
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
        let elapsed_frames = self
            .frame_counter
            .saturating_sub(self.rec_start_frame)
            .max(24);
        let dur_secs = elapsed_frames as f64 / 24.0;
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
        let filename = format!("{}{}_T{:02}.WAV", self.state.scene, suffix, take_num);

        let entry = TakeDto {
            id: format!("tk-{:04}", self.next_take_seq),
            scene: self.state.scene.clone(),
            take: take_num,
            roll: self.state.roll.clone(),
            tc_start: self.rec_start_tc.clone(),
            duration_secs: dur_secs,
            duration_tc: format_secs_tc(dur_secs),
            track_count: armed_names.len(),
            circled: false,
            wild_track: wild,
            false_take: false,
            notes: self.state.notes.clone(),
            filename,
            verified: true,
            track_names: armed_names,
        };
        self.next_take_seq += 1;
        self.state.takes.insert(0, entry);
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
        self.meter_clips.fill(false);
    }

    pub fn set_meter_ballistics(&mut self, decay_db_per_sec: f32, peak_hold_secs: f32) {
        self.meter_decay_db_per_sec = decay_db_per_sec.clamp(6.0, 60.0);
        self.meter_hold_secs = peak_hold_secs.clamp(0.0, 10.0);
    }

    pub fn tick_meters(&mut self) -> MeterFrameDto {
        self.phase += 0.14;
        self.frame_counter += 1;
        let tc = format_frames_tc(self.frame_counter / 2);
        self.state.timecode = tc.clone();

        let count = self.state.tracks.len();
        let block_frames = 32usize;
        self.interleaved_buf.resize(block_frames * count, 0.0);
        self.bases_buf.resize(count, 0.0);
        let virtual_mode = self.audio.active_input_id == VIRTUAL_DEVICE_ID;
        for (i, track) in self.state.tracks.iter().enumerate() {
            let base = if self.state.tone_active && track.armed && !track.ltc_channel {
                0.10_f32
            } else if self.audio.live_active {
                self.audio.tap.take_channel_peak(i)
            } else if virtual_mode && track.armed && !track.ltc_channel {
                let wave = ((self.phase * (1.0 + i as f64 * 0.23)).sin() * 0.5 + 0.5) as f32;
                let mod2 = ((self.phase * 0.37 + i as f64).cos() * 0.5 + 0.5) as f32;
                (0.015 + wave * mod2 * 0.38).min(0.92)
            } else {
                0.0_f32
            };
            self.bases_buf[i] = base;
            for f in 0..block_frames {
                self.interleaved_buf[f * count + i] = base;
            }
        }

        let mut peaks = Vec::with_capacity(count);
        let mut rms = Vec::with_capacity(count);
        let mut holds = Vec::with_capacity(count);
        let mut clips = Vec::with_capacity(count);
        let mut gr = Vec::with_capacity(count);

        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_tick)
            .as_secs_f32()
            .clamp(0.004, 0.1);
        self.last_tick = now;
        let fall_db = self.meter_decay_db_per_sec * dt;
        let rms_alpha = (dt / 0.18).clamp(0.05, 0.5);

        self.meter_peaks.resize(count, -60.0);
        self.meter_rms.resize(count, -64.0);
        self.meter_holds.resize(count, -60.0);
        self.meter_hold_timers.resize(count, 0.0);
        self.meter_clips.resize(count, false);

        for (i, track) in self.state.tracks.iter().enumerate() {
            let inst_db = linear_to_dbfs(self.bases_buf[i]).max(-60.0);
            if inst_db > CLIP_THRESHOLD_DBFS {
                self.meter_clips[i] = true;
            }
            if inst_db >= self.meter_peaks[i] {
                self.meter_peaks[i] = inst_db;
            } else {
                self.meter_peaks[i] = (self.meter_peaks[i] - fall_db).max(inst_db).max(-60.0);
            }
            let target_rms = (inst_db - 3.0).max(-64.0);
            self.meter_rms[i] += (target_rms - self.meter_rms[i]) * rms_alpha;

            if self.meter_hold_secs <= 0.01 {
                self.meter_holds[i] = -60.0;
                self.meter_hold_timers[i] = 0.0;
            } else if inst_db >= self.meter_holds[i] {
                self.meter_holds[i] = inst_db;
                self.meter_hold_timers[i] = self.meter_hold_secs;
            } else if self.meter_hold_timers[i] > 0.0 {
                self.meter_hold_timers[i] = (self.meter_hold_timers[i] - dt).max(0.0);
            } else {
                self.meter_holds[i] = (self.meter_holds[i] - fall_db * 0.75).max(-60.0);
            }

            peaks.push(self.meter_peaks[i]);
            rms.push(self.meter_rms[i]);
            holds.push(self.meter_holds[i]);
            clips.push(self.meter_clips[i]);
            gr.push(
                if track.dugan_mode == "AUTO" && track.armed && self.bases_buf[i] > 0.001 {
                    -((1.0 - self.bases_buf[i]) * 6.0).clamp(0.0, 12.0)
                } else {
                    0.0
                },
            );
        }

        let avg_level = self.bases_buf.iter().copied().fold(0.0_f32, f32::max);
        let spectrum_bins: Vec<f32> = (0..64)
            .map(|b| {
                if avg_level <= 0.0005 {
                    -84.0
                } else {
                    let norm = b as f32 / 64.0;
                    let shape = (1.0 - norm * 0.65).max(0.1);
                    (20.0 * (avg_level * shape).max(1e-5).log10()).clamp(-84.0, -4.0)
                }
            })
            .collect();

        MeterFrameDto {
            timecode: tc,
            frames_recorded: if self.state.transport == UiTransportState::Recording {
                self.frame_counter.saturating_sub(self.rec_start_frame) * 1000
            } else {
                0
            },
            peaks_dbfs: peaks,
            rms_dbfs: rms,
            peak_hold_dbfs: holds,
            clipped: clips,
            dugan_gr_db: gr,
            spectrum_bins,
            dpc_peak_us: 120 + ((self.frame_counter * 17) % 140),
            dpc_p99_us: 185 + ((self.frame_counter * 7) % 60),
            dpc_severity: "GREEN".into(),
        }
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
    let ss = total_secs % 60;
    let mm = (total_secs / 60) % 60;
    let hh = (total_secs / 3600) % 24;
    format!("{hh:02}:{mm:02}:{ss:02}:{ff:02}")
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
    fn record_stop_increments_and_false_take_decrements() {
        let mut eng = DesktopEngine::new();
        assert_eq!(eng.state.take, 4);
        assert!(eng.start_record().is_ok());
        assert!(eng.set_track_arm(0, false).is_err());
        assert!(eng.check_ui_close().is_err());
        let frame = eng.tick_meters();
        assert_eq!(frame.peaks_dbfs.len(), DEFAULT_TRACK_COUNT);
        assert!(eng.stop_record().is_ok());
        assert_eq!(eng.state.take, 5);
        assert!(eng.mark_false_take().is_ok());
        assert_eq!(eng.state.take, 4);
        assert!(eng.state.takes[0].false_take);
    }

    #[test]
    fn reports_and_preflight_execute_against_real_crates() {
        let eng = DesktopEngine::new();
        for fmt in ["pdf", "csv", "ale", "rpp"] {
            let res = export_roll_report(&eng.state, fmt);
            assert!(res.is_ok(), "format {fmt} failed: {res:?}");
            assert!(res.map(|r| r.byte_len > 20).unwrap_or(false));
        }
        let pre = run_cart_preflight(&eng.state);
        assert!(!pre.items.is_empty());
    }
}
