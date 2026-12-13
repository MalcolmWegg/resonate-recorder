//! Low-level RIFF/RF64 chunk scanner producing [`crate::BwfMetadata`].

use std::io::{Read, Seek, SeekFrom};

use crate::bext::BextChunk;
use crate::cue::CueChunk;
use crate::error::{BwfError, Result};
use crate::ixml::IxmlMetadata;
use crate::reader::BwfMetadata;
use crate::rf64::{Ds64Chunk, RF64_SENTINEL};
use crate::riff::{
    padded_len, WavFormat, BEXT_ID, CUE_ID, DATA_ID, DS64_ID, FMT_ID, IXML_ID, LIST_ID, RF64_ID,
    RIFF_ID, WAVE_ID,
};

/// Maximum metadata chunk size accepted during header scanning (64 MiB guard against corrupt headers).
const MAX_META_CHUNK_BYTES: u64 = 64 * 1024 * 1024;

/// Parse container and metadata chunks strictly from any `Read + Seek` stream.
pub fn parse_metadata_from_reader<R: Read + Seek>(inner: &mut R) -> Result<BwfMetadata> {
    parse_metadata_impl(inner, false)
}

/// Parse container and metadata chunks for crash recovery, stopping once the `data` chunk header
/// is found so unflushed audio bytes after a stale `data_size` are never parsed as RIFF chunks.
pub fn parse_metadata_for_recovery<R: Read + Seek>(inner: &mut R) -> Result<BwfMetadata> {
    parse_metadata_impl(inner, true)
}

fn parse_metadata_impl<R: Read + Seek>(inner: &mut R, stop_at_data: bool) -> Result<BwfMetadata> {
    let file_size = inner.seek(SeekFrom::End(0))?;
    inner.seek(SeekFrom::Start(0))?;
    if file_size < 12 {
        return Err(BwfError::InvalidHeader(format!(
            "file too small ({file_size} bytes)"
        )));
    }

    let mut top = [0u8; 12];
    inner.read_exact(&mut top)?;
    let container_id = [top[0], top[1], top[2], top[3]];
    let riff_header_size = u32::from_le_bytes([top[4], top[5], top[6], top[7]]);
    let wave_id = [top[8], top[9], top[10], top[11]];

    let is_rf64 = match container_id {
        RIFF_ID => false,
        RF64_ID => true,
        _ => {
            return Err(BwfError::InvalidHeader(format!(
                "expected RIFF or RF64, found {:?}",
                String::from_utf8_lossy(&container_id)
            )));
        }
    };
    if wave_id != WAVE_ID {
        return Err(BwfError::InvalidHeader(format!(
            "expected WAVE form type, found {:?}",
            String::from_utf8_lossy(&wave_id)
        )));
    }

    let mut ds64: Option<Ds64Chunk> = None;
    let mut format: Option<WavFormat> = None;
    let mut bext: Option<BextChunk> = None;
    let mut ixml: Option<IxmlMetadata> = None;
    let mut cues: Option<CueChunk> = None;
    let mut pending_adtl: Vec<Vec<u8>> = Vec::new();
    let mut data_info: Option<(u64, u64)> = None;

    let mut pos: u64 = 12;
    while pos + 8 <= file_size {
        inner.seek(SeekFrom::Start(pos))?;
        let mut hdr = [0u8; 8];
        inner.read_exact(&mut hdr)?;
        let id = [hdr[0], hdr[1], hdr[2], hdr[3]];
        let raw_size = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);

        let chunk_size: u64 = if id == DATA_ID && raw_size == RF64_SENTINEL {
            ds64.as_ref()
                .map(|d| d.data_size)
                .ok_or_else(|| BwfError::InvalidHeader("RF64 data sentinel without ds64".into()))?
        } else if raw_size == RF64_SENTINEL {
            ds64.as_ref()
                .and_then(|d| d.table.iter().find(|e| e.chunk_id == id))
                .map(|e| e.chunk_size)
                .ok_or_else(|| {
                    BwfError::InvalidHeader("RF64 sentinel without ds64 table entry".into())
                })?
        } else {
            raw_size as u64
        };

        let payload_start = pos + 8;
        if id == DATA_ID {
            data_info = Some((pos, chunk_size));
            if stop_at_data {
                break;
            }
            let next = payload_start.saturating_add(padded_len(chunk_size));
            if next > file_size {
                break;
            }
            pos = next;
            continue;
        }

        if payload_start.saturating_add(chunk_size) > file_size {
            return Err(BwfError::CorruptFile(format!(
                "chunk {:?} extends past EOF (offset {pos}, size {chunk_size}, file_size {file_size})",
                String::from_utf8_lossy(&id)
            )));
        }

        match id {
            DS64_ID => {
                let body = read_bounded_vec(inner, chunk_size)?;
                ds64 = Some(Ds64Chunk::from_bytes(&body)?);
            }
            FMT_ID => {
                let body = read_bounded_vec(inner, chunk_size)?;
                format = Some(WavFormat::from_fmt_bytes(&body)?);
            }
            BEXT_ID => {
                let body = read_bounded_vec(inner, chunk_size)?;
                bext = Some(BextChunk::from_bytes(&body)?);
            }
            IXML_ID => {
                let body = read_bounded_vec(inner, chunk_size)?;
                let text = String::from_utf8_lossy(&body);
                ixml = Some(IxmlMetadata::from_xml(&text)?);
            }
            CUE_ID => {
                let body = read_bounded_vec(inner, chunk_size)?;
                cues = Some(CueChunk::from_cue_bytes(&body)?);
            }
            LIST_ID => {
                let body = read_bounded_vec(inner, chunk_size)?;
                pending_adtl.push(body);
            }
            _ => {}
        }

        pos = payload_start.saturating_add(padded_len(chunk_size));
    }

    if let Some(cue_chunk) = cues.as_mut() {
        for adtl in &pending_adtl {
            cue_chunk.apply_adtl_list_bytes(adtl)?;
        }
    }

    let format = format.ok_or_else(|| BwfError::InvalidHeader("missing fmt chunk".into()))?;
    let (data_chunk_offset, data_size) =
        data_info.ok_or_else(|| BwfError::InvalidHeader("missing data chunk".into()))?;
    let data_payload_offset = data_chunk_offset + 8;
    let align = format.block_align() as u64;
    let frame_count = data_size / align;

    Ok(BwfMetadata {
        is_rf64,
        format,
        ds64,
        bext,
        ixml,
        cues,
        data_chunk_offset,
        data_payload_offset,
        data_size,
        frame_count,
        file_size,
        riff_header_size,
    })
}

fn read_bounded_vec<R: Read>(r: &mut R, len: u64) -> Result<Vec<u8>> {
    if len > MAX_META_CHUNK_BYTES {
        return Err(BwfError::ChunkTooLarge {
            chunk: "metadata".into(),
            size: len,
            max: MAX_META_CHUNK_BYTES,
        });
    }
    let mut buf = vec![0u8; len as usize];
    r.read_exact(&mut buf)?;
    Ok(buf)
}
