//! The spectrum: which inputs feed it, and its 64 bands.

use crate::cart::types::TrackDto;
use rr_playback::spectrum::SpectrumAnalyzer;

/// FFT window for the live RTA (~85 ms at 48 kHz, ~11.7 Hz bin spacing).
pub(super) const RTA_FFT_SIZE: usize = 4096;

/// Log-spaced display bands, 20 Hz–20 kHz (must match the UI's `binIndexToHz`).
pub const RTA_BANDS: usize = 64;

pub(super) const RTA_MIN_HZ: f32 = 20.0;

pub(super) const RTA_MAX_HZ: f32 = 20_000.0;

/// Reported for every band when no live input feeds the RTA.
pub const RTA_FLOOR_DB: f32 = -96.0;

/// Real FFT analyzer for the live RTA / spectrogram, folded into log-spaced display bands.
pub(super) struct RtaAnalyzer {
    fft: Option<SpectrumAnalyzer>,
    sample_rate: u32,
    pub(super) window: Vec<f32>,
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

impl RtaAnalyzer {
    pub(super) fn new() -> Self {
        Self {
            fft: None,
            sample_rate: 0,
            window: vec![0.0; RTA_FFT_SIZE],
        }
    }

    pub(super) fn floor() -> Vec<f32> {
        vec![RTA_FLOOR_DB; RTA_BANDS]
    }

    /// Analyze the latest window of `samples` (oldest first) and return `RTA_BANDS` dBFS values.
    pub(super) fn analyze(&mut self, sample_rate: u32) -> Vec<f32> {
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
