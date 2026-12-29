//! Per-drive continuous Always-Record ("Black-Box") safety tape engine with:
//! - Selectable target drive/folder (Primary, Backup, or dedicated scratch drive)
//! - User-configurable rolling GB space quota + 20 GB minimum free-space safety floor
//! - Selectable channel scope: Mix L/R only, All Armed tracks, or Custom track selection
//! - 1-click "Rescue Missed Take" stitching into a clean Poly BWF/iXML take.

mod segments;
#[cfg(test)]
pub use segments::prune_oldest_segments;
pub use segments::{list_ar_segments_sorted, tape_folder};
use segments::{measure_segments, TAPE};

mod tape_writer;
use tape_writer::{Anchor, TapeJob};

mod tape;
pub use tape::TapeSink;
use tape::{TapeQueue, MAX_WAIT_SAMPLES, MAX_WAIT_SECS};

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self};
use std::sync::{Arc, Mutex};

use rr_bwf::{TrackFunction, TrackInfo};
use serde::{Deserialize, Serialize};

use crate::audio::audio_io::ArChunk;
use crate::audio::input_route::UNPATCHED_SRC;
use crate::cart::types::FullStateDto;
use crate::takes::drive_writer::ChannelMap;
use crate::timecode::tc_clock::{parse_frame_rate, tc_day_samples};

const MIN_FREE_GB_SAFETY_FLOOR: f64 = 20.0;
const SEGMENT_SECS: u64 = 300; // 5-minute rolling safety segments

/// A tape that ends by a fault must not look as if it ran.
struct ToldIfItDies(Arc<Mutex<Option<String>>>);

impl Drop for ToldIfItDies {
    fn drop(&mut self) {
        if std::thread::panicking() {
            say(
                &self.0,
                Some("the tape stopped by a fault in the recorder. Switch it off and on".into()),
            );
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlwaysRecordTrackMode {
    MixOnly,
    ArmedTracks,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlwaysRecordConfigDto {
    pub enabled: bool,
    pub target_dir: String,
    pub max_gb: f64,
    pub track_mode: AlwaysRecordTrackMode,
    pub custom_track_indices: Vec<usize>,
}

impl Default for AlwaysRecordConfigDto {
    fn default() -> Self {
        Self {
            enabled: false,
            target_dir: String::new(),
            max_gb: 25.0,
            track_mode: AlwaysRecordTrackMode::MixOnly,
            custom_track_indices: vec![0, 1],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlwaysRecordStatusDto {
    pub active: bool,
    pub target_dir: String,
    pub used_gb: f64,
    pub max_gb: f64,
    pub segment_count: usize,
    pub paused_low_space: bool,
    pub status_message: String,
}

pub struct AlwaysRecordEngine {
    pub config: AlwaysRecordConfigDto,
    stop_tx: Option<mpsc::Sender<()>>,
    paused_low_space: Arc<Mutex<bool>>,
    status_message: Arc<Mutex<String>>,
    /// Why nothing reaches the drive although the tape is on.
    fault: Arc<Mutex<Option<String>>>,
    queue: Arc<TapeQueue>,
    sample_rate: u32,
    /// (track, input) of every channel on the tape, as it was started.
    layout: Vec<(usize, Option<usize>)>,
    min_free_gb: f64,
}

fn say(slot: &Mutex<Option<String>>, what: Option<String>) {
    if let Ok(mut s) = slot.lock() {
        *s = what;
    }
}

impl Default for AlwaysRecordEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AlwaysRecordEngine {
    pub fn new() -> Self {
        Self {
            config: AlwaysRecordConfigDto::default(),
            stop_tx: None,
            paused_low_space: Arc::new(Mutex::new(false)),
            status_message: Arc::new(Mutex::new("Always-Record OFF".into())),
            fault: Arc::default(),
            queue: Arc::default(),
            sample_rate: 48_000,
            layout: Vec::new(),
            min_free_gb: MIN_FREE_GB_SAFETY_FLOOR,
        }
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        // The old tape may still write what waits for it. It has no say in the next one.
        self.fault = Arc::default();
        self.queue = Arc::default();
        self.status_message = Arc::new(Mutex::new("Always-Record OFF".into()));
        self.paused_low_space = Arc::default();
    }

    /// Resolve which 0-based track indices should be captured based on the user's mode.
    pub fn resolve_selected_channels(&self, state: &FullStateDto) -> Vec<usize> {
        let mut indices: Vec<usize> = match self.config.track_mode {
            AlwaysRecordTrackMode::MixOnly => vec![0, 1],
            AlwaysRecordTrackMode::ArmedTracks => state
                .tracks
                .iter()
                .filter(|t| t.armed && !t.ltc_channel)
                .map(|t| t.index)
                .collect(),
            AlwaysRecordTrackMode::Custom => self
                .config
                .custom_track_indices
                .iter()
                .copied()
                .filter(|&idx| idx < state.tracks.len())
                .collect(),
        };
        if indices.is_empty() {
            indices.push(0);
        }
        indices
    }

    /// Track -> hardware input through the patchbay (same as the recorder); unpatched = silence.
    fn resolve_layout(&self, state: &FullStateDto) -> Vec<(usize, Option<usize>)> {
        self.resolve_selected_channels(state)
            .into_iter()
            .map(|i| (i, state.tracks.get(i).and_then(|t| t.input_source)))
            .collect()
    }

    /// The tape is running, but the operator has armed or patched something since it started.
    pub fn is_behind(&self, state: &FullStateDto) -> bool {
        self.stop_tx.is_some() && self.resolve_layout(state) != self.layout
    }

    /// Why the tape is not recording although it is switched on.
    pub fn fault(&self) -> Option<String> {
        if !self.config.enabled {
            return None;
        }
        if self.paused_low_space.lock().is_ok_and(|p| *p) {
            return self.status_message.lock().ok().map(|m| m.clone());
        }
        self.fault.lock().ok().and_then(|f| f.clone())
    }

    /// The tape goes on, but not all of it is there.
    pub fn hole(&self) -> Option<String> {
        let lost = self.queue.lost.load(Ordering::Acquire);
        let secs = lost as f64 / f64::from(self.sample_rate);
        (self.config.enabled && lost > 0).then(|| {
            format!("{secs:.1} s of sound are missing, they did not reach the drive in time")
        })
    }

    /// What the operator has to know, as a whole sentence.
    pub fn alert(&self) -> Option<String> {
        let dead = self
            .fault()
            .map(|e| format!("ALWAYS-RECORD IS NOT RECORDING: {e}"));
        dead.or_else(|| {
            let hole = self.hole()?;
            Some(format!("ALWAYS-RECORD GOES ON WITH A HOLE: {hole}"))
        })
    }

    /// Start background rolling BWF writer if enabled and target_dir is set; returns non-blocking sink.
    pub fn configure_and_start(
        &mut self,
        cfg: AlwaysRecordConfigDto,
        state: &FullStateDto,
        source_channels: usize,
        sample_rate: u32,
        tr_anchor: (u64, u64),
    ) -> Result<Option<TapeSink>, String> {
        self.stop();
        let mut clean = cfg;
        clean.max_gb = clean.max_gb.clamp(1.0, 2000.0);
        self.config = clean;

        if !self.config.enabled || self.config.target_dir.trim().is_empty() {
            return Ok(None);
        }

        let ar_dir = tape_folder(&self.config);

        self.layout = self.resolve_layout(state);
        let sources = self
            .layout
            .iter()
            .map(|(_, src)| src.unwrap_or(UNPATCHED_SRC));
        let sources: Vec<usize> = sources.collect();
        // Named like the cart, so a rescued take says which mic is on which channel.
        let names: Vec<TrackInfo> = (1u16..)
            .zip(&self.layout)
            .map(|(n, &(i, _))| TrackInfo {
                channel_index: n,
                interleave_index: n,
                name: state
                    .tracks
                    .get(i)
                    .map_or_else(|| format!("TRACK {}", i + 1), |t| t.name.clone()),
                function: state
                    .tracks
                    .get(i)
                    .map_or(TrackFunction::Iso, |t| TrackFunction::parse(&t.role)),
            })
            .collect();
        let src_ch = source_channels.max(1);
        let sr = sample_rate.max(8_000);
        self.sample_rate = sr;
        // One second of sound.
        let second = u64::from(sr) * src_ch as u64;
        let armed = format!(
            "ARMED ({}ch, cap {:.0} GB) → {}",
            names.len(),
            self.config.max_gb,
            ar_dir.display()
        );
        if let Ok(mut m) = self.status_message.lock() {
            m.clone_from(&armed);
        }
        let (abs, time_reference) = tr_anchor;
        let job = TapeJob {
            dir: ar_dir,
            names,
            map: ChannelMap::new(src_ch, &sources, true),
            fps: state.fps.clone(),
            sample_rate: sr,
            max_bytes: (self.config.max_gb * 1024.0 * 1024.0 * 1024.0) as u64,
            min_free_gb: self.min_free_gb,
            anchor: Anchor {
                abs,
                time_reference,
                day: tc_day_samples(parse_frame_rate(&state.fps), sr),
            },
            queue: Arc::clone(&self.queue),
            paused: Arc::clone(&self.paused_low_space),
            message: Arc::clone(&self.status_message),
            armed,
            fault: Arc::clone(&self.fault),
        };
        let (tx, sound) = mpsc::channel::<ArChunk>();
        let sink = TapeSink {
            tx,
            queue: Arc::clone(&self.queue),
            limit: (MAX_WAIT_SECS * second).min(MAX_WAIT_SAMPLES),
        };
        // The engine is locked here, and a drive that hangs must not hold up REC and STOP.
        let stop_tx = tape_writer::start(job, second, sound)
            .inspect_err(|e| say(&self.fault, Some(e.clone())))?;
        self.stop_tx = Some(stop_tx);
        Ok(Some(sink))
    }

    /// Everything but what is in the folder: see [`AlwaysRecordStatusDto::measured`].
    pub fn status(&self) -> AlwaysRecordStatusDto {
        let fault = self.fault();
        AlwaysRecordStatusDto {
            active: self.config.enabled && self.stop_tx.is_some() && fault.is_none(),
            target_dir: self.config.target_dir.clone(),
            used_gb: 0.0,
            max_gb: self.config.max_gb,
            segment_count: 0,
            paused_low_space: self.paused_low_space.lock().map(|g| *g).unwrap_or(false),
            status_message: match (fault, self.hole()) {
                (Some(e), _) => format!("NOT RECORDING: {e}"),
                (None, Some(hole)) => format!("RECORDING WITH A HOLE: {hole}"),
                (None, None) => self
                    .status_message
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default(),
            },
        }
    }
}

impl AlwaysRecordStatusDto {
    /// Reads the folder, so not while the engine is locked.
    pub fn measured(mut self) -> Self {
        let folder = Path::new(self.target_dir.trim()).join(TAPE);
        let (bytes, count) = measure_segments(&folder);
        self.used_gb = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        self.segment_count = count;
        self
    }
}

#[cfg(test)]
#[path = "always_record_bridge_tests.rs"]
mod truth_tests;

#[cfg(test)]
#[path = "always_record_bridge_more_tests.rs"]
mod tests;
