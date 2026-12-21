//! Meter ballistics (54 dB/s default DAW peak fall-off, 1.5s peak hold) and Virtual/Tone PCM generator.

use std::time::Instant;

use rr_core::{linear_to_dbfs, CLIP_THRESHOLD_DBFS};
use rr_playback::spectrum::SpectrumAnalyzer;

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
    rta: RtaAnalyzer,
}

/// FFT window for the live RTA (~85 ms at 48 kHz, ~11.7 Hz bin spacing).
const RTA_FFT_SIZE: usize = 4096;
/// Log-spaced display bands, 20 Hz–20 kHz (must match the UI's `binIndexToHz`).
pub const RTA_BANDS: usize = 64;
const RTA_MIN_HZ: f32 = 20.0;
const RTA_MAX_HZ: f32 = 20_000.0;
/// Reported for every band when no live input feeds the RTA.
pub const RTA_FLOOR_DB: f32 = -96.0;

/// Real FFT analyzer for the live RTA / spectrogram, folded into log-spaced display bands.
struct RtaAnalyzer {
    fft: Option<SpectrumAnalyzer>,
    sample_rate: u32,
    window: Vec<f32>,
}

impl RtaAnalyzer {
    fn new() -> Self {
        Self {
            fft: None,
            sample_rate: 0,
            window: vec![0.0; RTA_FFT_SIZE],
        }
    }

    fn floor() -> Vec<f32> {
        vec![RTA_FLOOR_DB; RTA_BANDS]
    }

    /// Analyze the latest window of `samples` (oldest first) and return `RTA_BANDS` dBFS values.
    fn analyze(&mut self, sample_rate: u32) -> Vec<f32> {
        if self.fft.is_none() || self.sample_rate != sample_rate {
            self.fft = SpectrumAnalyzer::new(RTA_FFT_SIZE, sample_rate, 1).ok();
            self.sample_rate = sample_rate;
        }
        let Some(fft) = self.fft.as_mut() else {
            return Self::floor();
        };
        fft.analyze_window(&self.window);
        fold_to_log_bands(
            fft.magnitudes_dbfs(),
            sample_rate as f32 / RTA_FFT_SIZE as f32,
        )
    }
}

/// Fold linear FFT bins (`bin_hz` apart) into `RTA_BANDS` log-spaced bands centred on the same
/// frequencies the UI draws. Each band takes the loudest bin inside its edges; bands narrower
/// than one bin (low end) interpolate the spectrum at the band centre instead.
pub(crate) fn fold_to_log_bands(mags_db: &[f32], bin_hz: f32) -> Vec<f32> {
    let lo = RTA_MIN_HZ.log10();
    let span = RTA_MAX_HZ.log10() - lo;
    let step = span / (RTA_BANDS - 1) as f32;
    let last = mags_db.len().saturating_sub(1);
    let at = |hz: f32| -> f32 {
        let pos = (hz / bin_hz).clamp(0.0, last as f32);
        let i = pos.floor() as usize;
        let j = (i + 1).min(last);
        let t = pos - i as f32;
        mags_db[i] + (mags_db[j] - mags_db[i]) * t
    };
    (0..RTA_BANDS)
        .map(|b| {
            if mags_db.is_empty() || bin_hz <= 0.0 {
                return RTA_FLOOR_DB;
            }
            let centre = lo + b as f32 * step;
            let f_lo = 10_f32.powf(centre - step * 0.5);
            let f_hi = 10_f32.powf(centre + step * 0.5);
            let k_lo = (f_lo / bin_hz).ceil() as usize;
            let k_hi = ((f_hi / bin_hz).floor() as usize).min(last);
            let v = if k_lo <= k_hi {
                mags_db[k_lo..=k_hi]
                    .iter()
                    .copied()
                    .fold(f32::MIN, f32::max)
            } else {
                at(10_f32.powf(centre))
            };
            v.max(RTA_FLOOR_DB)
        })
        .collect()
}

/// RTA source: hardware channels of PFL'd tracks if any track is PFL'd, otherwise the mix of
/// every patched, armed, non-LTC track. Returned as a bitmask (bit `ch` = hardware channel).
pub(crate) fn rta_source_mask(tracks: &[TrackDto]) -> u64 {
    let any_pfl = tracks.iter().any(|t| t.pfl && t.input_source.is_some());
    tracks
        .iter()
        .filter(|t| !t.ltc_channel)
        .filter(|t| if any_pfl { t.pfl } else { t.armed && !t.mute })
        .filter_map(|t| t.input_source)
        .filter(|&src| src < 64)
        .fold(0_u64, |m, src| m | (1_u64 << src))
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
            rta: RtaAnalyzer::new(),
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

        // Real RTA: FFT of the live PFL/mix feed captured by the audio tap. No live input = floor.
        let mask = rta_source_mask(tracks);
        audio.tap.set_rta_mask(mask);
        let spectrum_bins = if audio.live_active && mask != 0 {
            audio.tap.snapshot_rta(&mut self.rta.window);
            self.rta.analyze(audio.active_sample_rate.max(8_000))
        } else {
            RtaAnalyzer::floor()
        };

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

#[cfg(test)]
mod rta_tests {
    use super::*;

    fn sine(hz: f32, sr: u32, n: usize, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / sr as f32).sin())
            .collect()
    }

    fn band_for(hz: f32) -> usize {
        let lo = RTA_MIN_HZ.log10();
        let span = RTA_MAX_HZ.log10() - lo;
        (((hz.log10() - lo) / span) * (RTA_BANDS - 1) as f32).round() as usize
    }

    #[test]
    fn sine_peaks_in_its_own_band() {
        for &hz in &[100.0_f32, 1_000.0, 10_000.0] {
            let mut rta = RtaAnalyzer::new();
            rta.window = sine(hz, 48_000, RTA_FFT_SIZE, 0.5);
            let bands = rta.analyze(48_000);
            assert_eq!(bands.len(), RTA_BANDS);
            let (peak_idx, peak_db) = bands
                .iter()
                .copied()
                .enumerate()
                .fold((0, f32::MIN), |a, (i, v)| if v > a.1 { (i, v) } else { a });
            let want = band_for(hz);
            assert!(
                peak_idx.abs_diff(want) <= 1,
                "{hz} Hz peaked in band {peak_idx}, want ~{want}"
            );
            assert!(
                (peak_db - (-6.0)).abs() < 1.5,
                "{hz} Hz read {peak_db} dB, want ~-6"
            );
            // Far-away bands must be well below the tone: this is a spectrum, not a level meter.
            let far = if want > 32 { 5 } else { 58 };
            assert!(
                bands[far] < peak_db - 40.0,
                "{hz} Hz: band {far} = {} dB",
                bands[far]
            );
        }
    }

    #[test]
    fn silence_reads_floor() {
        let mut rta = RtaAnalyzer::new();
        let bands = rta.analyze(48_000);
        assert!(bands.iter().all(|&v| v <= RTA_FLOOR_DB + 0.01));
    }

    fn track(src: Option<usize>, armed: bool, pfl: bool) -> TrackDto {
        TrackDto {
            index: 0,
            number: 1,
            name: String::new(),
            role: String::new(),
            color_group: String::new(),
            armed,
            solo: false,
            pfl,
            mute: false,
            stereo_linked_next: false,
            gain_db: 0.0,
            pan: 0.0,
            dugan_mode: String::new(),
            dugan_weight_db: 0.0,
            dugan_gr_db: 0.0,
            input_source: src,
            ltc_channel: false,
        }
    }

    #[test]
    fn source_is_pfl_else_mix() {
        let mut tracks = vec![
            track(Some(0), true, false),
            track(Some(3), true, false),
            track(Some(5), false, false),
        ];
        assert_eq!(rta_source_mask(&tracks), 0b1001, "mix = patched + armed");
        tracks[2].pfl = true;
        assert_eq!(
            rta_source_mask(&tracks),
            1 << 5,
            "PFL overrides mix, even if unarmed"
        );
        tracks[2].input_source = None;
        assert_eq!(
            rta_source_mask(&tracks),
            0b1001,
            "unpatched PFL falls back to mix"
        );
    }
}
