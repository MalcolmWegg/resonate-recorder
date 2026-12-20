//! Meter ballistics (54 dB/s default DAW peak fall-off, 1.5s peak hold) and Virtual/Tone PCM generator.

use std::time::Instant;

use rr_core::{linear_to_dbfs, CLIP_THRESHOLD_DBFS};

use crate::audio_io::{LiveAudioSession, VIRTUAL_DEVICE_ID};
use crate::types::{MeterFrameDto, TrackDto, UiTransportState};

pub struct MeterProcessor {
    peaks: Vec<f32>,
    rms: Vec<f32>,
    holds: Vec<f32>,
    hold_timers: Vec<f32>,
    clips: Vec<bool>,
    decay_db_per_sec: f32,
    hold_secs: f32,
    last_tick: Instant,
    phase: f64,
    virtual_sample_phase: f64,
    bases_buf: Vec<f32>,
}

impl MeterProcessor {
    pub fn new(track_count: usize) -> Self {
        Self {
            peaks: vec![-60.0; track_count],
            rms: vec![-64.0; track_count],
            holds: vec![-60.0; track_count],
            hold_timers: vec![0.0; track_count],
            clips: vec![false; track_count],
            decay_db_per_sec: 54.0,
            hold_secs: 1.5,
            last_tick: Instant::now(),
            phase: 0.0,
            virtual_sample_phase: 0.0,
            bases_buf: vec![0.0_f32; track_count],
        }
    }

    pub fn clear_clips(&mut self) {
        self.clips.fill(false);
    }

    pub fn set_ballistics(&mut self, decay_db_per_sec: f32, peak_hold_secs: f32) {
        self.decay_db_per_sec = decay_db_per_sec.clamp(6.0, 120.0);
        self.hold_secs = peak_hold_secs.clamp(0.0, 10.0);
    }

    pub fn decay_db_per_sec(&self) -> f32 {
        self.decay_db_per_sec
    }

    pub fn hold_secs(&self) -> f32 {
        self.hold_secs
    }

    /// Advance meters by one UI tick; returns `(MeterFrameDto, dt_secs)` and optional
    /// synthesized PCM chunk when recording in Virtual/Tone mode.
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        tracks: &[TrackDto],
        audio: &LiveAudioSession,
        transport: UiTransportState,
        tone_active: bool,
        sample_rate: u32,
        record_virtual: bool,
        tc: String,
    ) -> (MeterFrameDto, Option<Vec<f32>>) {
        self.phase += 0.14;
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_tick)
            .as_secs_f32()
            .clamp(0.004, 0.1);
        self.last_tick = now;

        let count = tracks.len();
        self.bases_buf.resize(count, 0.0);
        let virtual_mode = audio.active_input_id == VIRTUAL_DEVICE_ID;
        let hw_peaks: [f32; 64] = if audio.live_active {
            core::array::from_fn(|ch| audio.tap.take_channel_peak(ch))
        } else {
            [0.0; 64]
        };
        for (i, track) in tracks.iter().enumerate() {
            let patched = track.input_source.is_some();
            // Live mode always meters the real hardware input (tone is not mixed into capture).
            let base = if audio.live_active {
                track
                    .input_source
                    .and_then(|src| hw_peaks.get(src).copied())
                    .unwrap_or(0.0)
            } else if tone_active && track.armed && !track.ltc_channel {
                0.10_f32
            } else if virtual_mode && patched && track.armed && !track.ltc_channel {
                let wave = ((self.phase * (1.0 + i as f64 * 0.23)).sin() * 0.5 + 0.5) as f32;
                let mod2 = ((self.phase * 0.37 + i as f64).cos() * 0.5 + 0.5) as f32;
                (0.015 + wave * mod2 * 0.38).min(0.92)
            } else {
                0.0_f32
            };
            self.bases_buf[i] = base;
        }

        let virtual_chunk = if transport == UiTransportState::Recording && record_virtual {
            Some(self.synth_recording_chunk(tracks, tone_active, sample_rate, dt))
        } else {
            None
        };

        let fall_db = self.decay_db_per_sec * dt;
        let rms_alpha = (dt / 0.18).clamp(0.05, 0.5);
        self.peaks.resize(count, -60.0);
        self.rms.resize(count, -64.0);
        self.holds.resize(count, -60.0);
        self.hold_timers.resize(count, 0.0);
        self.clips.resize(count, false);

        let (mut peaks, mut rms, mut holds, mut clips, mut gr) = (
            Vec::with_capacity(count),
            Vec::with_capacity(count),
            Vec::with_capacity(count),
            Vec::with_capacity(count),
            Vec::with_capacity(count),
        );

        for (i, track) in tracks.iter().enumerate() {
            let inst_db = linear_to_dbfs(self.bases_buf[i]).max(-60.0);
            if inst_db > CLIP_THRESHOLD_DBFS {
                self.clips[i] = true;
            }
            self.peaks[i] = if inst_db >= self.peaks[i] {
                inst_db
            } else {
                (self.peaks[i] - fall_db).max(inst_db).max(-60.0)
            };
            self.rms[i] += ((inst_db - 3.0).max(-64.0) - self.rms[i]) * rms_alpha;

            if self.hold_secs <= 0.01 {
                self.holds[i] = -60.0;
                self.hold_timers[i] = 0.0;
            } else if inst_db >= self.holds[i] {
                self.holds[i] = inst_db;
                self.hold_timers[i] = self.hold_secs;
            } else if self.hold_timers[i] > 0.0 {
                self.hold_timers[i] = (self.hold_timers[i] - dt).max(0.0);
            } else {
                self.holds[i] = (self.holds[i] - fall_db * 0.75).max(-60.0);
            }

            peaks.push(self.peaks[i]);
            rms.push(self.rms[i]);
            holds.push(self.holds[i]);
            clips.push(self.clips[i]);
            gr.push(
                if track.dugan_mode == "AUTO" && track.armed && self.bases_buf[i] > 0.001 {
                    -((1.0 - self.bases_buf[i]) * 6.0).clamp(0.0, 12.0)
                } else {
                    0.0
                },
            );
        }

        let avg = self.bases_buf.iter().copied().fold(0.0_f32, f32::max);
        let spectrum_bins = (0..64)
            .map(|b| {
                if avg <= 0.0005 {
                    -84.0
                } else {
                    let shape = (1.0 - (b as f32 / 64.0) * 0.65).max(0.1);
                    (20.0 * (avg * shape).max(1e-5).log10()).clamp(-84.0, -4.0)
                }
            })
            .collect();

        let frame = MeterFrameDto {
            timecode: tc,
            // Filled in by `DesktopEngine::tick_meters` from the real writer/telemetry state.
            frames_recorded: 0,
            peaks_dbfs: peaks,
            rms_dbfs: rms,
            peak_hold_dbfs: holds,
            clipped: clips,
            dugan_gr_db: gr,
            spectrum_bins,
            dpc_peak_us: 0,
            dpc_p99_us: 0,
            dpc_severity: "GREEN".into(),
            tc_source: String::new(),
            tc_locked: false,
            banners: Vec::new(),
            state_rev: 0,
        };
        (frame, virtual_chunk)
    }

    fn synth_recording_chunk(
        &mut self,
        tracks: &[TrackDto],
        tone_active: bool,
        sample_rate: u32,
        dt: f32,
    ) -> Vec<f32> {
        let armed: Vec<usize> = tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.armed && !t.ltc_channel)
            .map(|(i, _)| i)
            .collect();
        let ch = armed.len().max(1);
        let sr = f64::from(sample_rate.max(8_000));
        let frames = (f64::from(dt) * sr).round().clamp(128.0, 4800.0) as usize;
        let freq = if tone_active { 1000.0 } else { 440.0 };
        let step = 2.0 * std::f64::consts::PI * freq / sr;
        let mut buf = Vec::with_capacity(frames * ch);
        for _ in 0..frames {
            let s = self.virtual_sample_phase.sin() as f32;
            self.virtual_sample_phase =
                (self.virtual_sample_phase + step) % (2.0 * std::f64::consts::PI);
            if armed.is_empty() {
                buf.push(0.0);
            } else {
                for &idx in &armed {
                    let amp = if tone_active {
                        0.10
                    } else {
                        self.bases_buf.get(idx).copied().unwrap_or(0.0) * 0.6
                    };
                    buf.push(s * amp);
                }
            }
        }
        buf
    }
}
