//! Show / Cue Playback Engine control & transport (`docs/PLAYBACK_AND_TOOLKIT.md` §1–§5):
//! - Simultaneous Playback + Live Recording (never yields on REC)
//! - Named Cue Markers, Pre-Roll, 4-Beep Count-In (Q18), A–B Loop, Smooth Fades,
//!   Instant PA Panic Cut, Varispeed (25–200%), BPM Beat Grid, and Word-Jump Index.
//!
//! Real-time zero-allocation DSP bus rendering lives in [`crate::show_render`].

use std::path::Path;

use rr_bwf::BwfReader;
use rr_timecode::Timecode;

use crate::bpm::{detect_bpm, detect_song_sections, BeatGrid, DEFAULT_BPM};
use crate::error::{PlaybackError, Result};
use crate::markers::{AbLoop, MarkerBank, WordJumpIndex};
use crate::show_buses::{RealtimeLtcStreamer, ShowBusPatchbay};
use crate::thumper::{ClickBeepSynth, CountInConfig, ThumperConfig, ThumperGenerator};
use crate::varispeed::VarispeedState;

pub use crate::show_types::{ShowPlaybackConfig, ShowSong, ShowTransportState};

/// Production Show/Cue Playback Engine supporting simultaneous recording and 5-bus output.
pub struct ShowPlaybackEngine {
    pub(crate) config: ShowPlaybackConfig,
    pub(crate) state: ShowTransportState,
    pub(crate) song: Option<ShowSong>,
    pub(crate) varispeed: VarispeedState,
    pub(crate) ltc: RealtimeLtcStreamer,
    pub(crate) thumper: ThumperGenerator,
    pub(crate) click: ClickBeepSynth,
    pub(crate) count_in_samples_left: usize,
    pub(crate) count_in_beat_len: usize,
    pub(crate) count_in_next_beep: usize,
    pub(crate) count_in_beat_idx: u8,
    pub(crate) fade_pos: usize,
    pub(crate) fade_len: usize,
    pub(crate) fade_gain: f32,
    pub(crate) pa_panic_muted: bool,
    pub(crate) pa_panic_gain: f32,
    pub(crate) pa_panic_step: f32,
    pub(crate) last_click_beat: Option<i64>,
    live_recording_active: bool,
}

impl ShowPlaybackEngine {
    /// Construct a new Show Playback Engine with pre-allocated RT sub-engines.
    pub fn new(config: ShowPlaybackConfig) -> Result<Self> {
        if config.sample_rate == 0 {
            return Err(PlaybackError::InvalidSampleRate(config.sample_rate));
        }
        let ltc = RealtimeLtcStreamer::new(
            config.sample_rate,
            config.frame_rate,
            config.ltc_start_offset,
            config.ltc_amplitude,
        )?;
        let thumper = ThumperGenerator::new(config.sample_rate, config.thumper)?;
        let click = ClickBeepSynth::new(config.sample_rate)?;
        let ramp_samples = ((config.sample_rate as f32) * 0.002).max(1.0);
        Ok(Self {
            config,
            state: ShowTransportState::Stopped,
            song: None,
            varispeed: VarispeedState::default(),
            ltc,
            thumper,
            click,
            count_in_samples_left: 0,
            count_in_beat_len: 1,
            count_in_next_beep: 0,
            count_in_beat_idx: 0,
            fade_pos: 0,
            fade_len: 0,
            fade_gain: 1.0,
            pa_panic_muted: false,
            pa_panic_gain: 1.0,
            pa_panic_step: 1.0 / ramp_samples,
            last_click_beat: None,
            live_recording_active: false,
        })
    }

    /// Show Playback explicitly permits simultaneous playback + live recording.
    #[inline]
    pub fn simultaneous_record_allowed(&self) -> bool {
        true
    }

    /// Inform engine of live recording status (strictly informational — NEVER yields playback).
    #[inline]
    pub fn set_live_recording_active(&mut self, active: bool) {
        self.live_recording_active = active;
    }

    /// Returns whether live recording is currently active alongside Show Playback.
    #[inline]
    pub fn is_live_recording_active(&self) -> bool {
        self.live_recording_active
    }

    /// Load a BWF/WAV song from disk, auto-detect BPM/downbeat + sections, and lock LTC offset.
    pub fn load_bwf_song(
        &mut self,
        path: impl AsRef<Path>,
        title: impl Into<String>,
        ltc_start_offset: Timecode,
    ) -> Result<&ShowSong> {
        let mut reader = BwfReader::open(path)?;
        let meta = reader.metadata().clone();
        let channels = meta.format.channels as usize;
        if channels == 0 {
            return Err(PlaybackError::InvalidChannelCount(channels));
        }
        let mut pcm = Vec::with_capacity((meta.frame_count as usize).saturating_mul(channels));
        while reader.read_frames_f32(8192, &mut pcm)? > 0 {}
        self.load_pcm_song(
            title,
            meta.format.sample_rate,
            channels,
            pcm,
            ltc_start_offset,
            true,
        )
    }

    /// Load an in-memory PCM song (with optional Auto-BPM & auto-section analysis).
    pub fn load_pcm_song(
        &mut self,
        title: impl Into<String>,
        sample_rate: u32,
        channels: usize,
        pcm: Vec<f32>,
        ltc_start_offset: Timecode,
        auto_analyze: bool,
    ) -> Result<&ShowSong> {
        if sample_rate == 0 {
            return Err(PlaybackError::InvalidSampleRate(sample_rate));
        }
        if channels == 0 {
            return Err(PlaybackError::InvalidChannelCount(channels));
        }
        let total_frames = pcm.len() / channels;
        let grid = if auto_analyze {
            let est = detect_bpm(&pcm, channels, sample_rate)?;
            let bpm = if est.confidence > 0.05 {
                est.bpm
            } else {
                DEFAULT_BPM
            };
            BeatGrid::new(bpm, 4, est.downbeat_offset_secs, sample_rate)?
        } else {
            BeatGrid::new(DEFAULT_BPM, 4, 0.0, sample_rate)?
        };
        let mut markers = MarkerBank::default();
        if auto_analyze {
            for m in detect_song_sections(&pcm, channels, &grid) {
                markers.upsert(m);
            }
        }
        self.state = ShowTransportState::Stopped;
        self.varispeed.seek(0.0);
        self.ltc.set_start_offset(ltc_start_offset, 0)?;
        self.thumper.reset();
        self.click.reset();
        self.last_click_beat = None;

        self.song = Some(ShowSong {
            title: title.into(),
            sample_rate,
            channels,
            total_frames,
            pcm,
            click_stem_channel: None,
            grid,
            markers,
            ab_loop: AbLoop::default(),
            word_index: WordJumpIndex::default(),
            ltc_start_offset,
        });
        self.song.as_ref().ok_or(PlaybackError::NoAudioLoaded)
    }

    /// Borrow loaded song metadata/grid/markers.
    pub fn song(&self) -> Option<&ShowSong> {
        self.song.as_ref()
    }

    /// Mutably borrow loaded song (to adjust markers, BeatGrid, A–B loop, WordJumpIndex).
    pub fn song_mut(&mut self) -> Option<&mut ShowSong> {
        self.song.as_mut()
    }

    /// Current configuration.
    pub fn config(&self) -> &ShowPlaybackConfig {
        &self.config
    }

    /// Update Thumper configuration (Bus E).
    pub fn set_thumper_config(&mut self, cfg: ThumperConfig) -> Result<()> {
        self.thumper.apply_config(cfg)?;
        self.config.thumper = cfg;
        Ok(())
    }

    /// Update Count-In / Click configuration (Q18).
    pub fn set_count_in_config(&mut self, cfg: CountInConfig) {
        self.config.count_in = cfg;
    }

    /// Update Bus A–E physical output patchbay.
    pub fn set_patchbay(&mut self, patchbay: ShowBusPatchbay) {
        self.config.patchbay = patchbay;
    }

    /// Update varispeed ratio (`0.25..=2.00`) and synchronize LTC output rate immediately.
    pub fn set_varispeed(&mut self, ratio: f64) -> Result<()> {
        self.varispeed.set_ratio(ratio)?;
        self.ltc.set_speed_ratio(ratio)?;
        Ok(())
    }

    /// Current varispeed multiplier.
    #[inline]
    pub fn varispeed_ratio(&self) -> f64 {
        self.varispeed.ratio()
    }

    /// Current transport state.
    #[inline]
    pub fn state(&self) -> ShowTransportState {
        self.state
    }

    /// Current fractional playback cursor in frames.
    #[inline]
    pub fn position_frames(&self) -> f64 {
        self.varispeed.pos_frames()
    }

    /// Current Bus C LTC timecode.
    #[inline]
    pub fn current_ltc(&self) -> Timecode {
        self.ltc.current_timecode()
    }

    /// Start playback (optionally preceded by 4-beep Count-In per Q18).
    pub fn play(&mut self, with_count_in: bool) -> Result<()> {
        let Some(song) = &self.song else {
            return Err(PlaybackError::NoAudioLoaded);
        };
        let pos = self.varispeed.frame_index();
        self.ltc.sync_to_timeline_frame(pos)?;
        self.thumper.reset();
        self.click.reset();
        self.last_click_beat = None;

        self.fade_len = ((self.config.fade.fade_in_ms as f64 * 0.001)
            * self.config.sample_rate as f64)
            .round() as usize;
        self.fade_pos = 0;
        self.fade_gain = if self.fade_len == 0 { 1.0 } else { 0.0 };

        if with_count_in && self.config.count_in.enabled && self.config.count_in.beats > 0 {
            let beat_frames = (song.grid.frames_per_beat() / self.varispeed.ratio())
                .round()
                .max(1.0) as usize;
            let total_beats = self.config.count_in.beats as usize;
            self.count_in_beat_len = beat_frames;
            self.count_in_samples_left = beat_frames.saturating_mul(total_beats);
            self.count_in_next_beep = 0;
            self.count_in_beat_idx = 0;
            self.state = ShowTransportState::CountIn;
        } else {
            self.state = ShowTransportState::Playing;
        }
        Ok(())
    }

    /// Pause playback while retaining cursor.
    #[inline]
    pub fn pause(&mut self) {
        if matches!(
            self.state,
            ShowTransportState::Playing | ShowTransportState::CountIn
        ) {
            self.state = ShowTransportState::Paused;
        }
    }

    /// Stop playback immediately and rewind to frame 0.
    pub fn stop(&mut self) -> Result<()> {
        self.state = ShowTransportState::Stopped;
        self.varispeed.seek(0.0);
        self.thumper.reset();
        self.click.reset();
        self.last_click_beat = None;
        self.ltc.sync_to_timeline_frame(0)
    }

    /// Trigger a smooth configured Fade-Out and automatically transition to Stopped.
    pub fn stop_with_fade(&mut self) {
        if self.state != ShowTransportState::Playing {
            self.state = ShowTransportState::Stopped;
            return;
        }
        self.fade_len = ((self.config.fade.fade_out_ms as f64 * 0.001)
            * self.config.sample_rate as f64)
            .round()
            .max(1.0) as usize;
        self.fade_pos = 0;
        self.state = ShowTransportState::FadingOut;
    }

    /// Seek to an exact source frame and re-sync LTC & Thumper beat tracker.
    pub fn seek_frame(&mut self, frame: u64) -> Result<()> {
        let clamped = self
            .song
            .as_ref()
            .map(|s| frame.min(s.total_frames as u64))
            .unwrap_or(0);
        self.varispeed.seek(clamped as f64);
        self.thumper.reset();
        self.last_click_beat = None;
        self.ltc.sync_to_timeline_frame(clamped)
    }

    /// Jump to a named Cue Marker with configurable seconds/bars pre-roll and optional Count-In.
    pub fn jump_to_marker(
        &mut self,
        marker_id: &str,
        apply_preroll: bool,
        start_playback: bool,
        with_count_in: bool,
    ) -> Result<u64> {
        let target = {
            let song = self.song.as_ref().ok_or(PlaybackError::NoAudioLoaded)?;
            let marker = song
                .markers
                .get(marker_id)
                .ok_or_else(|| PlaybackError::MarkerNotFound(marker_id.to_string()))?;
            if apply_preroll {
                if let Some(bars) = self.config.pre_roll_bars {
                    song.grid.pre_roll_bars_from(marker.frame, bars)
                } else {
                    let pr = (self.config.pre_roll_secs.max(0.0) * song.sample_rate as f64).round()
                        as u64;
                    marker.frame.saturating_sub(pr)
                }
            } else {
                marker.frame
            }
        };
        self.seek_frame(target)?;
        if start_playback {
            self.play(with_count_in)?;
        }
        Ok(target)
    }

    /// Jump to the first word matching `query` in the song's [`WordJumpIndex`] with pre-roll.
    pub fn jump_to_word(&mut self, query: &str, pre_roll_frames: u64) -> Result<u64> {
        let target = {
            let song = self.song.as_ref().ok_or(PlaybackError::NoAudioLoaded)?;
            song.word_index
                .jump_frame_for_word(query, pre_roll_frames)
                .ok_or_else(|| PlaybackError::MarkerNotFound(format!("word:{query}")))?
        };
        self.seek_frame(target)?;
        Ok(target)
    }

    /// Instant **Panic Cut**: mutes PA Bus A cleanly (2 ms de-click ramp) without stopping
    /// live recording (`docs/PLAYBACK_AND_TOOLKIT.md` §3).
    #[inline]
    pub fn panic_cut(&mut self) {
        self.pa_panic_muted = true;
    }

    /// Release PA Panic Cut and smoothly restore PA Bus A gain.
    #[inline]
    pub fn release_panic_cut(&mut self) {
        self.pa_panic_muted = false;
    }

    /// Returns `true` when PA Bus A is muted by Panic Cut.
    #[inline]
    pub fn is_panic_cut_active(&self) -> bool {
        self.pa_panic_muted
    }
}
