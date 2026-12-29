//! Meter ballistics (54 dB/s default DAW peak fall-off, 1.5s peak hold).
//! Meters only ever show real captured input — nothing is synthesized.

use std::time::{Duration, Instant};

use rr_core::{linear_to_dbfs, CLIP_THRESHOLD_DBFS};
use rr_playback::spectrum::SpectrumAnalyzer;

use crate::audio::audio_io::LiveAudioSession;
use crate::audio::bus_matrix_types::OUTPUT_BUS_COUNT;
use crate::audio::monitor_bus::MixLevels;
use crate::cart::types::{MeterFrameDto, TrackDto};

pub struct MeterProcessor {
    peaks: Vec<f32>,
    rms: Vec<f32>,
    holds: Vec<f32>,
    hold_timers: Vec<f32>,
    clips: Vec<bool>,
    decay_db_per_sec: f32,
    hold_secs: f32,
    last_tick: Instant,
    bases_buf: Vec<f32>,
    /// What the output mixer measured, and whether the track meters show it (Q50).
    pub(crate) mix: MixLevels,
    pub(crate) post_fader: bool,
    buses: [f32; OUTPUT_BUS_COUNT],
    inputs: Vec<f32>,
    /// The same, but not only down to where a meter ends: is there nothing at all?
    exact: Vec<f32>,
    rta: RtaAnalyzer,
    /// When a window last asked for the spectrum.
    spectrum_asked: Option<Instant>,
}

/// Lowest level shown for an output bus.
const BUS_FLOOR_DB: f32 = -96.0;

/// Where measuring ends (`linear_to_dbfs`), below the noise of any real input.
const SILENCE_DB: f32 = -96.0;

/// The spectrum is worked out this long after a window has last asked for it.
const SPECTRUM_KEPT: Duration = Duration::from_secs(4);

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
        .filter(|t| !t.ltc_channel && !t.slate)
        .filter(|t| if any_pfl { t.pfl } else { t.armed && !t.mute })
        .filter_map(|t| t.input_source)
        .filter(|&src| src < 64)
        .fold(0_u64, |m, src| m | (1_u64 << src))
}

impl MeterProcessor {
    /// The peaks of all inputs of the interface in dBFS, input 1 first, down to -96.
    pub fn input_peaks(&self) -> &[f32] {
        &self.exact
    }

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
            bases_buf: vec![0.0_f32; track_count],
            mix: MixLevels::default(),
            post_fader: false,
            buses: [BUS_FLOOR_DB; OUTPUT_BUS_COUNT],
            inputs: Vec::new(),
            exact: Vec::new(),
            rta: RtaAnalyzer::new(),
            spectrum_asked: None,
        }
    }

    /// A window shows the spectrum. It says so again every second.
    pub fn spectrum_is_shown(&mut self) {
        self.spectrum_asked = Some(Instant::now());
    }

    fn spectrum(&mut self, tracks: &[TrackDto], audio: &LiveAudioSession) -> Vec<f32> {
        // FFT of the live PFL/mix feed captured by the audio tap. No live input = floor.
        let mask = rta_source_mask(tracks);
        audio.tap.set_rta_mask(mask);
        let asked = self.spectrum_asked;
        if asked.is_none_or(|at| at.elapsed() > SPECTRUM_KEPT) {
            return Vec::new();
        }
        if !audio.live_active || mask == 0 {
            return RtaAnalyzer::floor();
        }
        audio.tap.snapshot_rta(&mut self.rta.window);
        self.rta.analyze(audio.active_sample_rate.max(8_000))
    }

    /// Of one track, or of all.
    pub fn clear_clips(&mut self, channel: Option<usize>) {
        match channel {
            Some(one) => {
                if let Some(clip) = self.clips.get_mut(one) {
                    *clip = false;
                }
            }
            None => self.clips.fill(false),
        }
    }

    pub fn set_ballistics(&mut self, decay_db_per_sec: f32, peak_hold_secs: f32) {
        self.decay_db_per_sec = decay_db_per_sec.clamp(6.0, 120.0);
        self.hold_secs = peak_hold_secs.clamp(0.0, 10.0);
    }

    #[cfg(test)]
    pub fn decay_db_per_sec(&self) -> f32 {
        self.decay_db_per_sec
    }

    /// The level a track's meter shows: its input as recorded, or what the fader leaves of it.
    fn metered(&self, i: usize, track: &TrackDto) -> f32 {
        let input = self.bases_buf[i];
        // Timecode and the slate track never enter the mix, so they have no level there.
        if !self.post_fader || track.ltc_channel || track.slate {
            input
        } else if self.mix.live {
            self.mix.tracks.get(i).copied().unwrap_or(0.0)
        } else {
            // Outputs off: nothing runs through the strips, so work out what they would do.
            input * self.mix.strips.get(i).copied().unwrap_or(1.0)
        }
    }

    /// Advance meters by one UI tick from the real hardware input peaks.
    pub fn tick(
        &mut self,
        tracks: &[TrackDto],
        audio: &LiveAudioSession,
        tc: String,
    ) -> MeterFrameDto {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_tick)
            .as_secs_f32()
            .clamp(0.004, 0.1);
        self.last_tick = now;

        let count = tracks.len();
        self.bases_buf.resize(count, 0.0);
        let hw_peaks: [f32; 64] = if audio.live_active {
            core::array::from_fn(|ch| audio.tap.take_channel_peak(ch))
        } else {
            [0.0; 64]
        };
        for (i, track) in tracks.iter().enumerate() {
            // Only the real hardware input is metered; no interface = silence (-inf).
            let kept = !track.slate || audio.talkback.slate_is_kept(Duration::ZERO);
            self.bases_buf[i] = if audio.live_active && kept {
                track
                    .input_source
                    .and_then(|src| hw_peaks.get(src).copied())
                    .unwrap_or(0.0)
            } else {
                0.0
            };
        }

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
            // A clip is in the recording, whatever the fader does.
            if linear_to_dbfs(self.bases_buf[i]) > CLIP_THRESHOLD_DBFS {
                self.clips[i] = true;
            }
            let inst_db = linear_to_dbfs(self.metered(i, track)).max(-60.0);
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
            gr.push(track.dugan_gr_db);
        }

        for (shown, peak) in self.buses.iter_mut().zip(self.mix.buses) {
            let now_db = linear_to_dbfs(peak).max(BUS_FLOOR_DB);
            *shown = (*shown - fall_db).max(now_db);
        }
        self.inputs
            .resize(audio.active_channels.min(hw_peaks.len()), -60.0);
        for (shown, peak) in self.inputs.iter_mut().zip(hw_peaks) {
            *shown = (*shown - fall_db).max(linear_to_dbfs(peak)).max(-60.0);
        }
        self.exact.resize(self.inputs.len(), SILENCE_DB);
        for (exact, peak) in self.exact.iter_mut().zip(hw_peaks) {
            *exact = (*exact - fall_db).max(linear_to_dbfs(peak)).max(SILENCE_DB);
        }

        let spectrum_bins = self.spectrum(tracks, audio);

        MeterFrameDto {
            timecode: tc,
            // Filled in by `DesktopEngine::tick_meters` from the real writer/telemetry state.
            frames_recorded: 0,
            rec_sample_rate: 0,
            peaks_dbfs: peaks,
            rms_dbfs: rms,
            peak_hold_dbfs: holds,
            clipped: clips,
            input_peaks_dbfs: self.inputs.clone(),
            bus_peaks_dbfs: self.buses.to_vec(),
            dugan_gr_db: gr,
            spectrum_bins,
            dpc_peak_us: 0,
            dpc_p99_us: 0,
            dpc_severity: "GREEN".into(),
            tc_source: String::new(),
            tc_locked: false,
            tc_status: String::new(),
            user_bits: String::new(),
            banners: Vec::new(),
            state_rev: 0,
        }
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
            hpf_hz: 0.0,
            phase_invert: false,
            pan: 0.0,
            dugan_mode: String::new(),
            dugan_weight_db: 0.0,
            dugan_gr_db: 0.0,
            input_source: src,
            ltc_channel: false,
            slate: false,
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

    #[test]
    fn the_spectrum_is_worked_out_only_for_a_window_that_shows_it() {
        let audio = LiveAudioSession::new(2);
        let mut meters = MeterProcessor::new(1);
        let tracks = [track(Some(0), true, false)];
        let bins =
            |m: &mut MeterProcessor| m.tick(&tracks, &audio, String::new()).spectrum_bins;
        assert!(bins(&mut meters).is_empty());
        meters.spectrum_is_shown();
        assert_eq!(bins(&mut meters).len(), RTA_BANDS);
        meters.spectrum_asked = Instant::now().checked_sub(SPECTRUM_KEPT * 2);
        assert!(bins(&mut meters).is_empty());
    }

    #[test]
    fn levels_go_to_the_screen_in_few_digits() {
        let audio = LiveAudioSession::new(2);
        let mut frame = MeterProcessor::new(1).tick(&[], &audio, String::new());
        frame.peaks_dbfs = vec![-23.456_789, 0.0, -60.0];
        let sent = serde_json::to_string(&frame).unwrap_or_default();
        assert!(sent.contains(r#""peaksDbfs":[-23.46,0.0,-60.0]"#), "{sent}");
    }

    #[test]
    fn one_clip_light_goes_out_alone() {
        let mut meters = MeterProcessor::new(4);
        meters.clips.fill(true);
        meters.clear_clips(Some(2));
        meters.clear_clips(Some(99));
        assert_eq!(meters.clips, [true, true, false, true]);
        meters.clear_clips(None);
        assert_eq!(meters.clips, [false; 4]);
    }
}
