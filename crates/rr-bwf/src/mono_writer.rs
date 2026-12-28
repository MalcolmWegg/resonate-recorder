//! Monophonic ISO BWF/RF64 writer (one file per channel with `_T01.._T64` suffixing).

use std::path::{Path, PathBuf};

use crate::error::{BwfError, Result};
use crate::ixml::{default_tracks, mono_file_uid, TrackInfo};
use crate::riff::WavFormat;
use crate::sanitize::{build_take_path, resolve_collision, TakePathParams};
use crate::writer::{BwfWriter, WriterConfig};

/// Multi-file Monophonic ISO writer (Boom Recorder ISO workflow, `docs/BWF_IXML_SPEC.md` §3.5).
pub struct MonoBwfWriter {
    writers: Vec<BwfWriter>,
    channels: usize,
    channel_scratch: Vec<f32>,
}

impl MonoBwfWriter {
    /// Create one monophonic BWF/RF64 file per channel using `{base}/{PROJECT}/{ROLL}/{SCENE}_{TAKE}_T{NN}.WAV`.
    pub fn create(base_dir: impl AsRef<Path>, config: WriterConfig) -> Result<Self> {
        config.format.validate()?;
        let ch_count = config.format.channels;
        let tracks = if config.ixml.tracks.len() == ch_count as usize {
            config.ixml.tracks.clone()
        } else {
            default_tracks(ch_count)
        };

        let mut writers = Vec::with_capacity(ch_count as usize);
        let base_uid = config.ixml.file_uid.clone();

        for (idx, track) in tracks.iter().enumerate() {
            let track_num = if track.channel_index > 0 {
                track.channel_index
            } else {
                (idx + 1) as u16
            };
            let raw_path = build_take_path(
                base_dir.as_ref(),
                &TakePathParams {
                    project: &config.ixml.project,
                    roll: &config.ixml.tape,
                    scene: &config.ixml.scene,
                    take: &config.ixml.take,
                    wild_track: config.ixml.wild_track,
                    false_take: config.ixml.false_take,
                    mono_track: Some(track_num),
                },
            );
            let path = resolve_collision(&raw_path);

            let mono_fmt =
                WavFormat::new(1, config.format.sample_rate, config.format.sample_format)?;
            let mut mono_ixml = config.ixml.clone();
            mono_ixml.file_uid = mono_file_uid(&base_uid, track_num);
            mono_ixml.tracks = vec![TrackInfo {
                channel_index: 1,
                interleave_index: 1,
                name: track.name.clone(),
                function: track.function,
            }];

            let mut mono_bext = config.bext.clone();
            mono_bext.description.clear();
            let mut mono_cfg = WriterConfig::new(mono_fmt, mono_bext, mono_ixml);
            mono_cfg.cues = config.cues.clone();
            mono_cfg.force_rf64 = config.force_rf64;
            mono_cfg.junk_size_bytes = config.junk_size_bytes;
            mono_cfg.flush_interval_secs = config.flush_interval_secs;
            mono_cfg.never_overwrite = config.never_overwrite;
            mono_cfg.rf64_threshold_bytes = config.rf64_threshold_bytes;
            mono_cfg.populate_sound_devices_description = config.populate_sound_devices_description;

            writers.push(BwfWriter::create(&path, mono_cfg)?);
        }

        Ok(Self {
            writers,
            channels: ch_count as usize,
            channel_scratch: Vec::new(),
        })
    }

    /// De-interleave `samples` (`len % channels == 0`) and write each channel to its ISO file.
    pub fn write_interleaved_f32(&mut self, samples: &[f32]) -> Result<()> {
        if !samples.len().is_multiple_of(self.channels) {
            return Err(BwfError::InvalidFrameAlignment {
                actual: samples.len(),
                expected_multiple: self.channels,
            });
        }
        let frames = samples.len() / self.channels;
        self.channel_scratch.reserve(frames);

        for ch in 0..self.channels {
            self.channel_scratch.clear();
            for frame in 0..frames {
                self.channel_scratch
                    .push(samples[frame * self.channels + ch]);
            }
            self.writers[ch].write_interleaved_f32(&self.channel_scratch)?;
        }
        Ok(())
    }

    /// Flush headers on all monophonic ISO files.
    pub fn flush_all_headers(&mut self) -> Result<()> {
        for w in &mut self.writers {
            w.flush_header()?;
        }
        Ok(())
    }

    /// Finalize all monophonic ISO files and return their output paths.
    pub fn finalize(self) -> Result<Vec<PathBuf>> {
        let mut paths = Vec::with_capacity(self.writers.len());
        for w in self.writers {
            paths.push(w.finalize()?);
        }
        Ok(paths)
    }

    /// Output file paths for all channels.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.writers
            .iter()
            .map(|w| w.path().to_path_buf())
            .collect()
    }
}
