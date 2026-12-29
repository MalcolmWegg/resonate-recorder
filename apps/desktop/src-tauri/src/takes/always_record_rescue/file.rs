//! The take that is written from the tape.

use super::COPY_BLOCK_FRAMES;
use crate::cart::types::{FullStateDto, TakeDto};
use crate::takes::recorder_meta::{bext_from, speed_info};
use crate::timecode::tc_clock::{format_duration_hms, parse_frame_rate, samples_to_tc_str};
use rr_bwf::{BwfWriter, IxmlMetadata, SampleFormat, TrackInfo, WavFormat, WriterConfig};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Longest gap (seconds) bridged with silence. Behind a longer one the tape counts as stopped.
pub(super) const MAX_GAP_FILL_SECS: u64 = 10;

/// A rescue file being written.
pub(super) struct RescueFile {
    writer: BwfWriter,
    path: PathBuf,
    channels: u16,
    track_names: Vec<String>,
    sample_rate: u32,
    time_reference: u64,
    gap_frames: u64,
}

/// When the sound of a rescue file was heard, and its sample rate.
pub(super) struct Heard {
    pub(super) sample_rate: u32,
    pub(super) time_reference: u64,
    /// Seconds before now.
    pub(super) ago_secs: f64,
}

/// The operator must see it if there was less sound than asked for.
pub(super) fn say_if_short(mut take: TakeDto, asked_secs: f64) -> TakeDto {
    if take.duration_secs + 1.0 < asked_secs {
        let got = format!(" — only {:.0} s were on the tape", take.duration_secs);
        take.notes.push_str(&got);
    }
    take
}

impl RescueFile {
    pub(super) fn create(
        state: &FullStateDto,
        primary_dir: &Path,
        suffix: &str,
        tracks: Vec<TrackInfo>,
        heard: &Heard,
        note: &str,
    ) -> Result<Self, String> {
        let (sample_rate, time_reference) = (heard.sample_rate, heard.time_reference);
        let channels = tracks.len() as u16;
        let track_names = tracks.iter().map(|t| t.name.clone()).collect();
        // The same folder as the takes of this roll.
        let roll_dir = primary_dir.join(rr_bwf::sanitize_component(&state.roll));
        fs::create_dir_all(&roll_dir).map_err(|e| format!("create roll folder: {e}"))?;
        let fname = format!(
            "{}_T{:02}_{suffix}.WAV",
            rr_bwf::sanitize_component(&state.scene),
            state.take
        );
        let path = rr_bwf::resolve_collision(&roll_dir.join(fname));
        let fmt = WavFormat::new(channels, sample_rate, SampleFormat::Pcm24)
            .map_err(|e| format!("rescue format: {e}"))?;
        let bext = bext_from(heard.ago_secs, time_reference);
        let ixml = IxmlMetadata {
            project: state.project.clone(),
            scene: state.scene.clone(),
            take: format!("{:02}", state.take),
            tape: state.roll.clone(),
            ubits: state.user_bits.clone(),
            wild_track: true,
            note: note.to_owned(),
            speed: speed_info(&state.fps, sample_rate),
            tracks,
            ..IxmlMetadata::default()
        };
        let writer = BwfWriter::create(&path, WriterConfig::new(fmt, bext, ixml))
            .map_err(|e| format!("create rescue file: {e}"))?;
        Ok(Self {
            writer,
            path,
            channels,
            track_names,
            sample_rate,
            time_reference,
            gap_frames: 0,
        })
    }

    pub(super) fn write(&mut self, samples: &[f32]) -> Result<(), String> {
        self.writer
            .write_interleaved_f32(samples)
            .map_err(|e| format!("write rescue audio: {e}"))
    }

    pub(super) fn write_silence(&mut self, frames: u64) -> Result<(), String> {
        let block = vec![0.0_f32; (COPY_BLOCK_FRAMES as usize) * usize::from(self.channels)];
        let mut left = frames;
        while left > 0 {
            let n = left.min(COPY_BLOCK_FRAMES) as usize * usize::from(self.channels);
            self.write(&block[..n])?;
            left -= (n / usize::from(self.channels)) as u64;
        }
        self.gap_frames += frames;
        Ok(())
    }

    /// Finalize and describe the take. An empty file is deleted and reported as a failure.
    pub(super) fn finish(self, state: &FullStateDto, notes: String) -> Result<TakeDto, String> {
        let frames = self.writer.frames_written();
        let finalized = self.writer.finalize();
        if frames == 0 || finalized.is_err() {
            let _ = fs::remove_file(&self.path);
            return Err(match finalized {
                Err(e) => format!("finalize rescue file: {e}"),
                Ok(_) => "no audio was recovered".into(),
            });
        }
        let sr = self.sample_rate;
        let dur_secs = frames as f64 / f64::from(sr);
        let mut notes = notes;
        if self.gap_frames > 0 {
            let ms = self.gap_frames * 1000 / u64::from(sr);
            notes.push_str(&format!(" — {ms} ms of missing audio filled with silence"));
        }
        let filename = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(TakeDto {
            id: format!(
                "rescue-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0)
            ),
            scene: state.scene.clone(),
            take: state.take,
            roll: state.roll.clone(),
            tc_start: samples_to_tc_str(self.time_reference, parse_frame_rate(&state.fps), sr),
            duration_secs: dur_secs,
            duration_tc: format_duration_hms(dur_secs),
            track_count: usize::from(self.channels),
            circled: false,
            wild_track: true,
            false_take: false,
            notes,
            filename,
            file_path: Some(self.path.to_string_lossy().into_owned()),
            // Single copy on the primary drive — never mirror-verified.
            verified: false,
            track_names: self.track_names,
            sample_rate: Some(sr),
            sha256: None,
            mirror_verified: None,
            backup_path: None,
            edit_owed: false,
            moving: None,
            new_name: None,
        })
    }
}
