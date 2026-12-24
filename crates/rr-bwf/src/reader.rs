//! Streaming BWF & RF64 WAV reader with full metadata extraction and `data` chunk SHA-256 hashing.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::bext::BextChunk;
use crate::cue::CueChunk;
use crate::error::{BwfError, Result};
use crate::ixml::IxmlMetadata;
use crate::reader_parse::{parse_metadata_for_recovery, parse_metadata_from_reader};
use crate::rf64::Ds64Chunk;
use crate::riff::WavFormat;
use crate::samples::decode_to_f32_into;
use crate::sanitize::extended_windows_path;

/// Parsed structural and production metadata for a BWF/RF64 file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BwfMetadata {
    pub is_rf64: bool,
    pub format: WavFormat,
    pub ds64: Option<Ds64Chunk>,
    pub bext: Option<BextChunk>,
    pub ixml: Option<IxmlMetadata>,
    pub cues: Option<CueChunk>,
    /// Byte offset of the `"data"` FourCC header.
    pub data_chunk_offset: u64,
    /// Byte offset of the first audio sample byte (`data_chunk_offset + 8`).
    pub data_payload_offset: u64,
    /// Authoritative byte length of the `data` chunk payload.
    pub data_size: u64,
    /// Total sample frames per channel (`data_size / block_align`).
    pub frame_count: u64,
    /// Total file length on disk when opened.
    pub file_size: u64,
    /// Raw RIFF/RF64 header size field (32-bit).
    pub riff_header_size: u32,
}

impl BwfMetadata {
    /// Duration of the audio stream in seconds.
    pub fn duration_secs(&self) -> f64 {
        if self.format.sample_rate == 0 {
            0.0
        } else {
            self.frame_count as f64 / self.format.sample_rate as f64
        }
    }
}

/// Streaming BWF/RF64 reader over any `Read + Seek` source.
pub struct BwfReader<R: Read + Seek> {
    inner: R,
    metadata: BwfMetadata,
    current_frame: u64,
    raw_scratch: Vec<u8>,
}

impl BwfReader<BufReader<File>> {
    /// Open a BWF/RF64 file from disk and parse all container + metadata chunks.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let target = extended_windows_path(path.as_ref());
        let file = File::open(target)?;
        Self::from_reader(BufReader::new(file))
    }

    /// Open a file that is still being written, or whose writer was cut off. Everything the
    /// header vouches for can be read; sound behind that is not mistaken for broken chunks.
    pub fn open_unfinished(path: impl AsRef<Path>) -> Result<Self> {
        let target = extended_windows_path(path.as_ref());
        let mut inner = BufReader::new(File::open(target)?);
        let metadata = parse_metadata_for_recovery(&mut inner)?;
        inner.seek(SeekFrom::Start(metadata.data_payload_offset))?;
        Ok(Self {
            inner,
            metadata,
            current_frame: 0,
            raw_scratch: Vec::new(),
        })
    }
}

/// Read only the metadata of a BWF/RF64 file (fast path for Take Browser).
pub fn read_metadata(path: impl AsRef<Path>) -> Result<BwfMetadata> {
    let reader = BwfReader::open(path)?;
    Ok(reader.metadata)
}

/// Read header metadata tolerating unflushed audio bytes after the `data` chunk header.
pub fn read_metadata_for_recovery(path: impl AsRef<Path>) -> Result<BwfMetadata> {
    let target = extended_windows_path(path.as_ref());
    let file = File::open(target)?;
    let mut br = BufReader::new(file);
    parse_metadata_for_recovery(&mut br)
}

/// Compute the SHA-256 digest of a file's raw `data` chunk payload bytes.
pub fn hash_data_chunk(path: impl AsRef<Path>) -> Result<[u8; 32]> {
    let mut reader = BwfReader::open(path)?;
    reader.data_sha256()
}

impl<R: Read + Seek> BwfReader<R> {
    /// Parse a BWF/RF64 stream from any `Read + Seek` implementation.
    pub fn from_reader(mut inner: R) -> Result<Self> {
        let metadata = parse_metadata_from_reader(&mut inner)?;
        inner.seek(SeekFrom::Start(metadata.data_payload_offset))?;
        Ok(Self {
            inner,
            metadata,
            current_frame: 0,
            raw_scratch: Vec::new(),
        })
    }

    /// Borrow parsed container and production metadata.
    pub fn metadata(&self) -> &BwfMetadata {
        &self.metadata
    }

    /// Seek to an exact 0-based sample frame inside the `data` chunk.
    pub fn seek_frame(&mut self, frame: u64) -> Result<()> {
        let clamped = frame.min(self.metadata.frame_count);
        let byte_off = clamped
            .checked_mul(self.metadata.format.block_align() as u64)
            .and_then(|o| self.metadata.data_payload_offset.checked_add(o))
            .ok_or(BwfError::SizeOverflow("seek_frame"))?;
        self.inner.seek(SeekFrom::Start(byte_off))?;
        self.current_frame = clamped;
        Ok(())
    }

    /// Read up to `max_frames` raw interleaved audio bytes into `out`; returns frames read.
    pub fn read_frames_raw(&mut self, max_frames: usize, out: &mut Vec<u8>) -> Result<usize> {
        read_frames_raw_from(
            &mut self.inner,
            &self.metadata,
            &mut self.current_frame,
            max_frames,
            out,
        )
    }

    /// Read up to `max_frames` decoded interleaved `f32` samples and add them to the end of `out`;
    /// returns frames read. A caller that wants only the new ones clears `out` first.
    pub fn read_frames_f32(&mut self, max_frames: usize, out: &mut Vec<f32>) -> Result<usize> {
        self.raw_scratch.clear();
        let frames = read_frames_raw_from(
            &mut self.inner,
            &self.metadata,
            &mut self.current_frame,
            max_frames,
            &mut self.raw_scratch,
        )?;
        if frames > 0 {
            decode_to_f32_into(&self.raw_scratch, self.metadata.format.sample_format, out)?;
        }
        Ok(frames)
    }

    /// Compute the SHA-256 hash of the entire raw `data` chunk payload in streaming 64 KiB blocks.
    pub fn data_sha256(&mut self) -> Result<[u8; 32]> {
        let saved_frame = self.current_frame;
        self.inner
            .seek(SeekFrom::Start(self.metadata.data_payload_offset))?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 65_536];
        let mut remaining = self.metadata.data_size;
        while remaining > 0 {
            let chunk = (remaining as usize).min(buf.len());
            self.inner.read_exact(&mut buf[..chunk])?;
            hasher.update(&buf[..chunk]);
            remaining -= chunk as u64;
        }
        self.seek_frame(saved_frame)?;
        let digest = hasher.finalize();
        let mut out = [0u8; 32];
        out.copy_from_slice(&digest);
        Ok(out)
    }
}

fn read_frames_raw_from<R: Read>(
    inner: &mut R,
    metadata: &BwfMetadata,
    current_frame: &mut u64,
    max_frames: usize,
    out: &mut Vec<u8>,
) -> Result<usize> {
    let remaining = metadata.frame_count.saturating_sub(*current_frame);
    let to_read = (max_frames as u64).min(remaining) as usize;
    if to_read == 0 {
        return Ok(0);
    }
    let byte_len = to_read * metadata.format.block_align() as usize;
    let start = out.len();
    out.resize(start + byte_len, 0);
    inner.read_exact(&mut out[start..start + byte_len])?;
    *current_frame += to_read as u64;
    Ok(to_read)
}
