//! Crash-safe Polyphonic/Single-File BWF & RF64 WAV writer with periodic header flushing.

use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::background_sync::BackgroundSync;
use crate::bext::BextChunk;
use crate::cue::CueChunk;
use crate::error::{BwfError, Result};
use crate::header::{build_header_block, EncodedMetaChunks, HeaderParams, MIN_RIFF_JUNK_SIZE};
use crate::ixml::IxmlMetadata;
use crate::rf64::DS64_MIN_DISK_SPAN;
use crate::riff::{padded_len, WavFormat};
use crate::samples::encode_f32_into;
use crate::sanitize::extended_windows_path;
pub use crate::writer_config::WriterConfig;

/// Crash-safe streaming BWF/RF64 WAV writer.
pub struct BwfWriter {
    path: PathBuf,
    file: File,
    /// `None` = the writer secures the file itself, and waits for the drive.
    sync: Option<BackgroundSync>,
    format: WavFormat,
    bext: BextChunk,
    ixml: IxmlMetadata,
    cues: Option<CueChunk>,
    meta_encoded: EncodedMetaChunks,
    is_rf64: bool,
    junk_size: u32,
    data_payload_offset: u64,
    data_bytes_written: u64,
    frames_written: u64,
    flush_interval: Duration,
    last_flush: Instant,
    rf64_threshold: u64,
    encode_scratch: Vec<u8>,
    finalized: bool,
}

impl BwfWriter {
    /// Create a new BWF/RF64 WAV file and flush its initial header to disk.
    pub fn create(path: impl AsRef<Path>, mut config: WriterConfig) -> Result<Self> {
        config.format.validate()?;
        if config.populate_sound_devices_description && config.bext.description.is_empty() {
            let fname = path.as_ref().file_name().and_then(|n| n.to_str());
            config
                .bext
                .set_sound_devices_description(&config.ixml, fname);
        }
        let mut junk_size = config.junk_size_bytes;
        if !config.force_rf64 && junk_size < MIN_RIFF_JUNK_SIZE {
            junk_size = MIN_RIFF_JUNK_SIZE;
        }
        // Keep JUNK size even for clean RIFF word alignment.
        junk_size += junk_size & 1;

        let target = extended_windows_path(path.as_ref());
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let meta_encoded = EncodedMetaChunks::encode(
            &config.format,
            &config.bext,
            &config.ixml,
            config.cues.as_ref(),
        )?;
        let header = build_header_block(
            &HeaderParams {
                is_rf64: config.force_rf64,
                junk_size: Some(junk_size),
                format: &config.format,
                bext: &config.bext,
                ixml: &config.ixml,
                cues: config.cues.as_ref(),
                data_bytes: 0,
                sample_count: 0,
                data_padded_on_disk: false,
                trailing_chunks_bytes: 0,
            },
            &meta_encoded,
        )?;
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .create_new(config.never_overwrite)
            .read(true)
            .write(true)
            .open(&target)?;
        if let Err(e) = file.write_all(&header).and_then(|()| file.sync_data()) {
            drop(file);
            if config.never_overwrite {
                // It was made here just now. An empty file would only take up its name.
                let _ = std::fs::remove_file(&target);
            }
            return Err(e.into());
        }

        Ok(Self {
            path: path.as_ref().to_path_buf(),
            file,
            sync: BackgroundSync::open(&target).ok(),
            format: config.format,
            bext: config.bext,
            ixml: config.ixml,
            cues: config.cues,
            meta_encoded,
            is_rf64: config.force_rf64,
            junk_size,
            data_payload_offset: header.len() as u64,
            data_bytes_written: 0,
            frames_written: 0,
            flush_interval: Duration::from_secs(config.flush_interval_secs.max(1)),
            last_flush: Instant::now(),
            rf64_threshold: config.rf64_threshold_bytes,
            encode_scratch: Vec::new(),
            finalized: false,
        })
    }

    /// Write interleaved normalized `f32` audio samples (`samples.len()` must be a multiple of channels).
    pub fn write_interleaved_f32(&mut self, samples: &[f32]) -> Result<()> {
        let ch = self.format.channels as usize;
        if !samples.len().is_multiple_of(ch) {
            return Err(BwfError::InvalidFrameAlignment {
                actual: samples.len(),
                expected_multiple: ch,
            });
        }
        self.encode_scratch.clear();
        encode_f32_into(samples, self.format.sample_format, &mut self.encode_scratch);
        let raw_len = self.encode_scratch.len();
        self.check_rf64_upgrade(raw_len as u64)?;
        self.file.write_all(&self.encode_scratch)?;
        self.record_written(raw_len as u64)?;
        self.maybe_periodic_flush()
    }

    /// Write already-encoded interleaved PCM/float bytes (`raw.len()` must be a multiple of `block_align`).
    pub fn write_raw_frames(&mut self, raw: &[u8]) -> Result<()> {
        let align = self.format.block_align() as usize;
        if !raw.len().is_multiple_of(align) {
            return Err(BwfError::InvalidFrameAlignment {
                actual: raw.len(),
                expected_multiple: align,
            });
        }
        self.check_rf64_upgrade(raw.len() as u64)?;
        self.file.write_all(raw)?;
        self.record_written(raw.len() as u64)?;
        self.maybe_periodic_flush()
    }

    /// Force an immediate crash-safe header flush + `fsync` to disk.
    pub fn flush_header(&mut self) -> Result<()> {
        self.write_header_to_disk(false)?;
        self.file.sync_data()?;
        self.last_flush = Instant::now();
        Ok(())
    }

    /// Update the BEXT `TimeReference` (samples since midnight) after the file was created,
    /// e.g. once the exact first-sample position is known. Persisted immediately via a
    /// header flush; the BEXT chunk size never changes so the `data` offset is unaffected.
    pub fn set_time_reference(&mut self, samples_since_midnight: u64) -> Result<()> {
        self.bext.time_reference = samples_since_midnight;
        let body = self.bext.to_bytes();
        if body.len() != self.meta_encoded.bext_body.len() {
            return Err(BwfError::InvalidHeader(format!(
                "bext size changed on TimeReference update: {} != {}",
                body.len(),
                self.meta_encoded.bext_body.len()
            )));
        }
        self.meta_encoded.bext_body = body;
        self.flush_header()
    }

    /// The exact position of the first sample, and where in the file REC was pressed. The marker
    /// needs its place in the header from the start ([`WriterConfig::cues`]); a file without one
    /// gets none.
    pub fn set_start(&mut self, samples_since_midnight: u64, rec_pressed_at: u32) -> Result<()> {
        if let Some(point) = self.cues.as_mut().and_then(|c| c.points.first_mut()) {
            point.sample_offset = rec_pressed_at;
        }
        if let Some(cues) = &self.cues {
            self.meta_encoded.cue_body = Some(cues.to_cue_bytes()?);
        }
        self.set_time_reference(samples_since_midnight)
    }

    /// Current BEXT `TimeReference`.
    pub fn time_reference(&self) -> u64 {
        self.bext.time_reference
    }

    /// Finalize RIFF/RF64 sizes, append odd-byte RIFF pad if needed, and `sync_all()`.
    pub fn finalize(mut self) -> Result<PathBuf> {
        self.finalize_inner()?;
        Ok(self.path.clone())
    }

    /// Path of the output WAV file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Total frames written so far.
    pub fn frames_written(&self) -> u64 {
        self.frames_written
    }

    /// Total raw audio payload bytes written so far.
    pub fn data_bytes_written(&self) -> u64 {
        self.data_bytes_written
    }

    /// Whether this file is currently using the RF64 container format.
    pub fn is_rf64(&self) -> bool {
        self.is_rf64
    }

    fn record_written(&mut self, bytes: u64) -> Result<()> {
        let align = self.format.block_align() as u64;
        self.data_bytes_written = self
            .data_bytes_written
            .checked_add(bytes)
            .ok_or(BwfError::SizeOverflow("data_bytes_written"))?;
        self.frames_written = self.data_bytes_written / align;
        Ok(())
    }

    fn check_rf64_upgrade(&mut self, incoming_bytes: u64) -> Result<()> {
        if self.is_rf64 {
            return Ok(());
        }
        let projected_data = self
            .data_bytes_written
            .checked_add(incoming_bytes)
            .ok_or(BwfError::SizeOverflow("projected_data"))?;
        let projected_riff = self
            .data_payload_offset
            .saturating_sub(8)
            .saturating_add(padded_len(projected_data));
        if projected_riff > self.rf64_threshold || projected_data > self.rf64_threshold {
            let ds64_span = DS64_MIN_DISK_SPAN as u32;
            if self.junk_size < ds64_span {
                return Err(BwfError::InvalidHeader(
                    "insufficient JUNK space for in-place RF64 upgrade".into(),
                ));
            }
            self.junk_size -= ds64_span;
            self.is_rf64 = true;
            self.write_header_to_disk(false)?;
        }
        Ok(())
    }

    fn maybe_periodic_flush(&mut self) -> Result<()> {
        let Some(sync) = self.sync.as_mut() else {
            if self.last_flush.elapsed() >= self.flush_interval {
                self.flush_header()?;
            }
            return Ok(());
        };
        if !sync.is_idle()? || self.last_flush.elapsed() < self.flush_interval {
            return Ok(());
        }
        self.write_header_to_disk(false)?;
        if let Some(sync) = self.sync.as_mut() {
            sync.begin()?;
        }
        self.last_flush = Instant::now();
        Ok(())
    }

    fn write_header_to_disk(&mut self, finalizing: bool) -> Result<()> {
        let header = build_header_block(
            &HeaderParams {
                is_rf64: self.is_rf64,
                junk_size: Some(self.junk_size),
                format: &self.format,
                bext: &self.bext,
                ixml: &self.ixml,
                cues: self.cues.as_ref(),
                data_bytes: self.data_bytes_written,
                sample_count: self.frames_written,
                data_padded_on_disk: finalizing,
                trailing_chunks_bytes: 0,
            },
            &self.meta_encoded,
        )?;
        if header.len() as u64 != self.data_payload_offset {
            return Err(BwfError::InvalidHeader(format!(
                "header size invariant violated: {} != {}",
                header.len(),
                self.data_payload_offset
            )));
        }
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header)?;
        self.file.seek(SeekFrom::Start(
            self.data_payload_offset + self.data_bytes_written,
        ))?;
        Ok(())
    }

    fn finalize_inner(&mut self) -> Result<()> {
        if self.finalized {
            return Ok(());
        }
        // The file is closed properly either way; what went wrong before is told afterwards.
        let earlier = self.sync.take().map_or(Ok(()), |mut s| s.wait());
        self.check_rf64_upgrade(0)?;
        if (self.data_bytes_written & 1) == 1 {
            self.file.write_all(&[0u8])?;
        }
        self.write_header_to_disk(true)?;
        self.file.sync_all()?;
        self.finalized = true;
        Ok(earlier?)
    }
}

impl Drop for BwfWriter {
    fn drop(&mut self) {
        let _ = self.finalize_inner();
    }
}

#[cfg(test)]
mod sync_tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    use super::*;
    use crate::samples::SampleFormat;

    const BLOCK: usize = 480;

    fn writer(name: &str) -> BwfWriter {
        let dir = std::env::temp_dir().join(format!("rr-sync-{}-{name}", std::process::id()));
        let fmt = WavFormat::new(2, 48_000, SampleFormat::Pcm24).unwrap();
        let mut cfg = WriterConfig::new(fmt, BextChunk::default(), IxmlMetadata::default());
        cfg.flush_interval_secs = 1;
        BwfWriter::create(dir.join("a.wav"), cfg).unwrap()
    }

    fn on_disk(w: &BwfWriter) -> u64 {
        std::fs::metadata(w.path()).unwrap().len() - w.data_payload_offset
    }

    /// Writes for `ms`; the longest one block took.
    fn write_for(w: &mut BwfWriter, ms: u64) -> Result<Duration> {
        let (t, mut longest) = (Instant::now(), Duration::ZERO);
        while t.elapsed() < Duration::from_millis(ms) {
            let a = Instant::now();
            w.write_interleaved_f32(&[0.25; BLOCK * 2])?;
            longest = longest.max(a.elapsed());
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(longest)
    }

    #[test]
    fn a_slow_drive_does_not_keep_sound_in_the_app() {
        let mut w = writer("slow");
        let asked = Arc::new(AtomicU32::new(0));
        let n = Arc::clone(&asked);
        w.sync = BackgroundSync::start(move || {
            n.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(900));
            Ok(())
        })
        .ok();
        let longest = write_for(&mut w, 1_700).unwrap();
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert!(longest < Duration::from_millis(400), "{longest:?}");
        assert_eq!(on_disk(&w), w.data_bytes_written());
    }

    #[test]
    fn a_drive_that_hangs_holds_the_writer_after_two_seconds() {
        let mut w = writer("hung");
        w.sync = BackgroundSync::start(|| {
            std::thread::sleep(Duration::from_millis(3_500));
            Ok(())
        })
        .ok();
        let longest = write_for(&mut w, 3_300).unwrap();
        assert!(longest > Duration::from_millis(1_000), "{longest:?}");
    }

    #[test]
    fn an_error_of_the_drive_reaches_the_writer() {
        let mut w = writer("error");
        w.sync = BackgroundSync::start(|| Err(std::io::Error::other("drive is full"))).ok();
        let e = write_for(&mut w, 1_500).unwrap_err();
        assert!(e.to_string().contains("drive is full"), "{e}");

        let mut w = writer("error-at-the-end");
        w.sync = BackgroundSync::start(|| Err(std::io::Error::other("drive is full"))).ok();
        w.write_interleaved_f32(&[0.25; BLOCK * 2]).unwrap();
        w.sync.as_mut().unwrap().begin().unwrap();
        assert!(w.finalize().is_err());
    }
}
