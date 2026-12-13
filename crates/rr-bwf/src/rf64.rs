//! RF64 `ds64` chunk serialization and parsing (EBU Tech 3306).

use serde::{Deserialize, Serialize};

use crate::error::{BwfError, Result};

/// Maximum size representable in a standard 32-bit RIFF field (`0xFFFF_FFFF`).
pub const RF64_SENTINEL: u32 = u32::MAX;
/// Byte threshold above which a file MUST use RF64 (`u32::MAX` bytes).
pub const RF64_THRESHOLD_BYTES: u64 = u32::MAX as u64;
/// Fixed body size of a `ds64` chunk with zero extra table entries.
pub const DS64_MIN_BODY_SIZE: usize = 28;
/// Total on-disk size of a minimal `ds64` chunk (8-byte header + 28-byte body).
pub const DS64_MIN_DISK_SPAN: u64 = 36;

/// Optional 64-bit size override entry inside a `ds64` chunk table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ds64TableEntry {
    /// FourCC identifier of the oversized chunk.
    pub chunk_id: [u8; 4],
    /// 64-bit size of that chunk.
    pub chunk_size: u64,
}

/// RF64 `ds64` chunk containing 64-bit container, data, and sample counts.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Ds64Chunk {
    /// 64-bit equivalent of the top-level RIFF size (`total_file_size - 8`).
    pub riff_size: u64,
    /// 64-bit size of the `data` chunk payload in bytes.
    pub data_size: u64,
    /// Total sample frames per channel (`data_size / block_align`).
    pub sample_count: u64,
    /// Optional table entries for additional >4 GiB chunks.
    pub table: Vec<Ds64TableEntry>,
}

impl Ds64Chunk {
    /// Construct a standard `ds64` chunk with no extra table entries.
    pub const fn new(riff_size: u64, data_size: u64, sample_count: u64) -> Self {
        Self {
            riff_size,
            data_size,
            sample_count,
            table: Vec::new(),
        }
    }

    /// Serialize the `ds64` chunk body (without the 8-byte `ds64` chunk header).
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let table_len = u32::try_from(self.table.len())
            .map_err(|_| BwfError::SizeOverflow("ds64 table_length"))?;
        let mut out = Vec::with_capacity(DS64_MIN_BODY_SIZE + self.table.len() * 12);
        out.extend_from_slice(&self.riff_size.to_le_bytes());
        out.extend_from_slice(&self.data_size.to_le_bytes());
        out.extend_from_slice(&self.sample_count.to_le_bytes());
        out.extend_from_slice(&table_len.to_le_bytes());
        for entry in &self.table {
            out.extend_from_slice(&entry.chunk_id);
            out.extend_from_slice(&entry.chunk_size.to_le_bytes());
        }
        Ok(out)
    }

    /// Parse a `ds64` chunk body.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < DS64_MIN_BODY_SIZE {
            return Err(BwfError::InvalidHeader(format!(
                "ds64 chunk too short: {} bytes (expected >= {DS64_MIN_BODY_SIZE})",
                bytes.len()
            )));
        }
        let riff_size = read_u64_le(bytes, 0)?;
        let data_size = read_u64_le(bytes, 8)?;
        let sample_count = read_u64_le(bytes, 16)?;
        let table_len = read_u32_le(bytes, 24)? as usize;

        let expected = DS64_MIN_BODY_SIZE
            .checked_add(
                table_len
                    .checked_mul(12)
                    .ok_or(BwfError::SizeOverflow("ds64 table size"))?,
            )
            .ok_or(BwfError::SizeOverflow("ds64 total size"))?;
        if bytes.len() < expected {
            return Err(BwfError::CorruptFile(format!(
                "ds64 chunk truncated: {} bytes, table requires {expected}",
                bytes.len()
            )));
        }

        let mut table = Vec::with_capacity(table_len);
        for idx in 0..table_len {
            let base = DS64_MIN_BODY_SIZE + idx * 12;
            let mut chunk_id = [0u8; 4];
            chunk_id.copy_from_slice(&bytes[base..base + 4]);
            let chunk_size = read_u64_le(bytes, base + 4)?;
            table.push(Ds64TableEntry {
                chunk_id,
                chunk_size,
            });
        }

        Ok(Self {
            riff_size,
            data_size,
            sample_count,
            table,
        })
    }
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| BwfError::CorruptFile("unexpected EOF reading u32".into()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64_le(bytes: &[u8], offset: usize) -> Result<u64> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or_else(|| BwfError::CorruptFile("unexpected EOF reading u64".into()))?;
    Ok(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}
