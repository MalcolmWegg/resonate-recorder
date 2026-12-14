//! `rr-playback` — On-Set Show/Cue Playback Engine, Take Review Player, 50 Hz Thumper,
//! Auto-BPM & Beat Grid, Sample Pad, Sequential Playlist, FFT Spectrum/Waterfall Analyzer,
//! Channel Clip Finder, and WildTrax-Parity Audio Toolkit.

pub mod bpm;
pub mod bpm_analysis;
pub mod clip_finder;
pub mod error;
pub mod markers;
pub mod playlist;
pub mod sample_pad;
pub mod show_buses;
pub mod show_engine;
pub mod show_render;
pub mod show_types;
pub mod spectrum;
pub mod take_player;
pub mod thumper;
pub mod toolkit;
pub mod varispeed;

pub use bpm::{
    detect_bpm, detect_song_sections, BarBeatPosition, BeatGrid, BpmEstimate, TapTempo,
    DEFAULT_BPM, MAX_BPM, MIN_BPM, TAP_TEMPO_TIMEOUT_SECS,
};
pub use clip_finder::{
    scan_bwf_clips, scan_pcm_clips, ChannelClipStats, ClipEvent, TakeClipReport,
};
pub use error::{PlaybackError, Result};
pub use markers::{
    evaluate_fade_curve, AbLoop, CueMarker, FadeConfig, FadeCurve, MarkerBank, WordJumpIndex,
    WordTimestamp,
};
pub use playlist::{PlaylistItem, ReviewPlaylist};
pub use sample_pad::{SamplePadBank, SamplePadSlotConfig, DEFAULT_PAD_COUNT, MAX_PAD_COUNT};
pub use show_buses::{RealtimeLtcStreamer, ShowBusBuffers, ShowBusPatchbay};
pub use show_engine::{ShowPlaybackConfig, ShowPlaybackEngine, ShowSong, ShowTransportState};
pub use spectrum::{
    PeakFrequency, SpectrumAnalyzer, MAX_FFT_SIZE, MIN_FFT_SIZE, SPECTRUM_FLOOR_DBFS,
};
pub use take_player::{LoadedTakeInfo, TakePlayerState, TakeReviewPlayer};
pub use thumper::{
    ClickBeepSynth, CountInConfig, ThumperConfig, ThumperGenerator, DEFAULT_THUMPER_FREQ_HZ,
    MAX_THUMPER_DECAY_MS, MAX_THUMPER_FREQ_HZ, MIN_THUMPER_DECAY_MS, MIN_THUMPER_FREQ_HZ,
};
pub use toolkit::{
    batch_retag_takes, encode_ble_timecode_payload, parse_ble_timecode_payload,
    place_by_timecode_merge, recall_snapshot, split_poly_to_mono, stitch_auto_split_parts,
    BleDeviceKind, BleTimecodeDevice, BleTimecodeEvent, BleTimecodeProvider, CartAction,
    ConformMergeReport, GuestModeGuard, MockBleTimecodeProvider, NoteBank, RecallSafeMask,
    SessionSnapshot, ToolkitSignalGenerator, ToolkitSignalMode,
};
pub use varispeed::{
    catmull_rom, sample_interleaved_cubic, validate_varispeed, VarispeedState, MAX_VARISPEED,
    MIN_VARISPEED, VARISPEED_DOUBLE, VARISPEED_HALF, VARISPEED_NORMAL,
};

/// Return the canonical crate identifier.
pub fn crate_name() -> &'static str {
    "rr-playback"
}
