//! Shared BWF/RF64 header serialization used by writers, in-place re-tagging, and crash recovery.

use crate::bext::BextChunk;
use crate::cue::CueChunk;
use crate::error::{BwfError, Result};
use crate::ixml::IxmlMetadata;
use crate::rf64::{Ds64Chunk, DS64_MIN_DISK_SPAN, RF64_SENTINEL};
use crate::riff::{
    chunk_disk_span, padded_len, write_chunk, write_junk_chunk, WavFormat, BEXT_ID, CUE_ID,
    DATA_ID, DS64_ID, FMT_ID, IXML_ID, LIST_ID, RF64_ID, RIFF_ID, WAVE_ID,
};

/// Default `JUNK` chunk reservation (4096 bytes per `docs/BWF_IXML_SPEC.md` §1.3).
pub const DEFAULT_JUNK_SIZE: u32 = 4096;
/// Minimum `JUNK` body size on non-RF64 files so in-place RIFF -> RF64 upgrade always fits `ds64`.
pub const MIN_RIFF_JUNK_SIZE: u32 = DS64_MIN_DISK_SPAN as u32;

/// Inputs required to serialize a complete container header up to the `data` payload start.
pub struct HeaderParams<'a> {
    pub is_rf64: bool,
    /// `Some(n)` writes a `JUNK` chunk with body length `n`; `None` omits the `JUNK` chunk.
    pub junk_size: Option<u32>,
    pub format: &'a WavFormat,
    pub bext: &'a BextChunk,
    pub ixml: &'a IxmlMetadata,
    pub cues: Option<&'a CueChunk>,
    /// Current audio payload byte count (exact unpadded `data` chunk payload).
    pub data_bytes: u64,
    /// Current sample frames per channel.
    pub sample_count: u64,
    /// Whether an odd-length `data` chunk has its trailing 1-byte RIFF alignment pad written on disk.
    pub data_padded_on_disk: bool,
    /// Bytes of any chunks strictly following the word-aligned `data` chunk.
    pub trailing_chunks_bytes: u64,
}

/// Pre-serialized metadata chunk bodies so size calculations and writes stay consistent.
pub struct EncodedMetaChunks {
    pub fmt_body: [u8; 40],
    pub bext_body: Vec<u8>,
    pub ixml_body: Vec<u8>,
    pub cue_body: Option<Vec<u8>>,
    pub adtl_body: Option<Vec<u8>>,
}

impl EncodedMetaChunks {
    /// Serialize `fmt `, `bext`, `iXML`, and optional `cue `/`LIST(adtl)` bodies once.
    pub fn encode(
        format: &WavFormat,
        bext: &BextChunk,
        ixml: &IxmlMetadata,
        cues: Option<&CueChunk>,
    ) -> Result<Self> {
        let fmt_body = format.to_fmt_bytes()?;
        let bext_body = bext.to_bytes();
        let ixml_body = ixml.to_xml()?.into_bytes();
        let (cue_body, adtl_body) = match cues {
            Some(c) if !c.is_empty() => (Some(c.to_cue_bytes()?), c.to_adtl_list_bytes()?),
            _ => (None, None),
        };
        Ok(Self {
            fmt_body,
            bext_body,
            ixml_body,
            cue_body,
            adtl_body,
        })
    }

    /// Combined on-disk byte span of `fmt `, `bext`, `iXML`, and optional cue chunks.
    pub fn total_disk_span(&self) -> u64 {
        let mut span = chunk_disk_span(self.fmt_body.len() as u64)
            + chunk_disk_span(self.bext_body.len() as u64)
            + chunk_disk_span(self.ixml_body.len() as u64);
        if let Some(cue) = &self.cue_body {
            span += chunk_disk_span(cue.len() as u64);
        }
        if let Some(adtl) = &self.adtl_body {
            span += chunk_disk_span(adtl.len() as u64);
        }
        span
    }
}

/// Compute the required `JUNK` chunk body size (`Some(Some(n))` or `Some(None)` to omit `JUNK`)
/// so that `needed` metadata bytes fit cleanly within `available` header bytes before `data`.
/// Returns `None` if an in-place rewrite cannot preserve `data_chunk_offset`.
pub fn compute_in_place_junk(available: u64, needed: u64) -> Option<Option<u32>> {
    if available == needed {
        Some(None)
    } else if available >= needed.saturating_add(8) {
        let junk_body = available - needed - 8;
        if junk_body.is_multiple_of(2) {
            u32::try_from(junk_body).ok().map(Some)
        } else {
            None
        }
    } else {
        None
    }
}

/// Serialize the complete container header up to and including the 8-byte `"data"` chunk header.
pub fn build_header_block(params: &HeaderParams<'_>, meta: &EncodedMetaChunks) -> Result<Vec<u8>> {
    let prefix_len: u64 = if params.is_rf64 {
        12 + DS64_MIN_DISK_SPAN
    } else {
        12
    };
    let junk_span: u64 = match params.junk_size {
        Some(n) => chunk_disk_span(n as u64),
        None => 0,
    };
    let header_len = prefix_len
        .checked_add(junk_span)
        .and_then(|v| v.checked_add(meta.total_disk_span()))
        .and_then(|v| v.checked_add(8)) // "data" + size
        .ok_or(BwfError::SizeOverflow("header_len"))?;

    let data_span_on_disk = if params.data_padded_on_disk || params.trailing_chunks_bytes > 0 {
        padded_len(params.data_bytes)
    } else {
        params.data_bytes
    };
    let total_file_size = header_len
        .checked_add(data_span_on_disk)
        .and_then(|v| v.checked_add(params.trailing_chunks_bytes))
        .ok_or(BwfError::SizeOverflow("total_file_size"))?;
    let riff_size_64 = total_file_size
        .checked_sub(8)
        .ok_or(BwfError::SizeOverflow("riff_size_64"))?;

    let mut out = Vec::with_capacity(header_len as usize);
    if params.is_rf64 {
        out.extend_from_slice(&RF64_ID);
        out.extend_from_slice(&RF64_SENTINEL.to_le_bytes());
        out.extend_from_slice(&WAVE_ID);
        let ds64 = Ds64Chunk::new(riff_size_64, params.data_bytes, params.sample_count);
        let ds64_bytes = ds64.to_bytes()?;
        write_chunk(&mut out, DS64_ID, &ds64_bytes)?;
    } else {
        let riff_size_32 = u32::try_from(riff_size_64).map_err(|_| BwfError::ChunkTooLarge {
            chunk: "RIFF".into(),
            size: riff_size_64,
            max: u32::MAX as u64,
        })?;
        out.extend_from_slice(&RIFF_ID);
        out.extend_from_slice(&riff_size_32.to_le_bytes());
        out.extend_from_slice(&WAVE_ID);
    }

    if let Some(junk_n) = params.junk_size {
        write_junk_chunk(&mut out, junk_n);
    }
    write_chunk(&mut out, FMT_ID, &meta.fmt_body)?;
    write_chunk(&mut out, BEXT_ID, &meta.bext_body)?;
    write_chunk(&mut out, IXML_ID, &meta.ixml_body)?;
    if let Some(cue) = &meta.cue_body {
        write_chunk(&mut out, CUE_ID, cue)?;
    }
    if let Some(adtl) = &meta.adtl_body {
        write_chunk(&mut out, LIST_ID, adtl)?;
    }

    out.extend_from_slice(&DATA_ID);
    let data_hdr_size = if params.is_rf64 {
        RF64_SENTINEL
    } else {
        u32::try_from(params.data_bytes).map_err(|_| BwfError::ChunkTooLarge {
            chunk: "data".into(),
            size: params.data_bytes,
            max: u32::MAX as u64,
        })?
    };
    out.extend_from_slice(&data_hdr_size.to_le_bytes());
    Ok(out)
}
