//! Configuration, transport state, and loaded song structures for [`crate::ShowPlaybackEngine`].

use rr_timecode::{FrameRate, Timecode};
use serde::{Deserialize, Serialize};

use crate::bpm::BeatGrid;
use crate::markers::{AbLoop, FadeConfig, MarkerBank, WordJumpIndex};
use crate::show_buses::ShowBusPatchbay;
use crate::thumper::{CountInConfig, ThumperConfig};

/// Transport state of [`crate::ShowPlaybackEngine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ShowTransportState {
    #[default]
    Stopped,
    CountIn,
    Playing,
    Paused,
    FadingOut,
}

/// Configuration for [`crate::ShowPlaybackEngine`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShowPlaybackConfig {
    pub sample_rate: u32,
    pub frame_rate: FrameRate,
    pub ltc_start_offset: Timecode,
    pub ltc_amplitude: f32,
    pub fade: FadeConfig,
    pub count_in: CountInConfig,
    pub thumper: ThumperConfig,
    pub pre_roll_secs: f64,
    pub pre_roll_bars: Option<u32>,
    pub patchbay: ShowBusPatchbay,
}

impl Default for ShowPlaybackConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            frame_rate: FrameRate::Fps23_976,
            ltc_start_offset: Timecode::new(1, 0, 0, 0),
            ltc_amplitude: 0.35,
            fade: FadeConfig::default(),
            count_in: CountInConfig::default(),
            thumper: ThumperConfig::default(),
            pre_roll_secs: 2.0,
            pre_roll_bars: None,
            patchbay: ShowBusPatchbay::default(),
        }
    }
}

/// Loaded backing track + beat grid + markers + optional dedicated click stem channel.
#[derive(Debug, Clone)]
pub struct ShowSong {
    pub title: String,
    pub sample_rate: u32,
    pub channels: usize,
    pub total_frames: usize,
    pub pcm: Vec<f32>,
    /// Optional channel index carrying a pre-rendered click stem (routed to Earwig only).
    pub click_stem_channel: Option<usize>,
    pub grid: BeatGrid,
    pub markers: MarkerBank,
    pub ab_loop: AbLoop,
    pub word_index: WordJumpIndex,
    pub ltc_start_offset: Timecode,
}
