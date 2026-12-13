//! Standard WAV `cue ` chunk and optional `LIST/adtl` (`labl`) cue marker labels.

use serde::{Deserialize, Serialize};

use crate::error::{BwfError, Result};
use crate::riff::{write_chunk, ADTL_ID, DATA_ID, LABL_ID};

/// Default label for the pre-roll record-start cue marker.
pub const PRE_ROLL_MARKER_LABEL: &str = "REC START";

/// A single sample-accurate WAV cue marker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CuePoint {
    /// Unique cue identifier (`dwName`).
    pub id: u32,
    /// Exact sample-frame offset inside the `data` chunk (`dwSampleOffset`).
    pub sample_offset: u32,
    /// Optional human-readable label stored in a companion `LIST/adtl` `labl` subchunk.
    pub label: Option<String>,
}

/// Collection of WAV cue markers (`cue ` chunk + optional `LIST/adtl` labels).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CueChunk {
    /// Ordered cue markers.
    pub points: Vec<CuePoint>,
}

impl CueChunk {
    /// Create a `CueChunk` containing a single pre-roll `REC START` marker at `pre_roll_frames`.
    pub fn pre_roll_marker(pre_roll_frames: u32) -> Self {
        Self {
            points: vec![CuePoint {
                id: 1,
                sample_offset: pre_roll_frames,
                label: Some(PRE_ROLL_MARKER_LABEL.to_owned()),
            }],
        }
    }

    /// True if there are no cue points.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Serialize the `cue ` chunk body (4-byte count + 24 bytes per cue point).
    pub fn to_cue_bytes(&self) -> Result<Vec<u8>> {
        let count = u32::try_from(self.points.len())
            .map_err(|_| BwfError::SizeOverflow("cue point count"))?;
        let mut out = Vec::with_capacity(4 + self.points.len() * 24);
        out.extend_from_slice(&count.to_le_bytes());
        for pt in &self.points {
            out.extend_from_slice(&pt.id.to_le_bytes());
            out.extend_from_slice(&pt.sample_offset.to_le_bytes());
            out.extend_from_slice(&DATA_ID);
            out.extend_from_slice(&0u32.to_le_bytes()); // dwChunkStart
            out.extend_from_slice(&0u32.to_le_bytes()); // dwBlockStart
            out.extend_from_slice(&pt.sample_offset.to_le_bytes());
        }
        Ok(out)
    }

    /// Parse a `cue ` chunk body.
    pub fn from_cue_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 4 {
            return Err(BwfError::InvalidMetadata(format!(
                "cue chunk too short: {} bytes",
                bytes.len()
            )));
        }
        let count = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        let required = 4usize
            .checked_add(
                count
                    .checked_mul(24)
                    .ok_or(BwfError::SizeOverflow("cue chunk byte length"))?,
            )
            .ok_or(BwfError::SizeOverflow("cue chunk byte length"))?;
        if bytes.len() < required {
            return Err(BwfError::CorruptFile(format!(
                "cue chunk truncated: {} bytes, need {required} for {count} points",
                bytes.len()
            )));
        }

        let mut points = Vec::with_capacity(count);
        for i in 0..count {
            let base = 4 + i * 24;
            let id = u32::from_le_bytes([
                bytes[base],
                bytes[base + 1],
                bytes[base + 2],
                bytes[base + 3],
            ]);
            let sample_offset = u32::from_le_bytes([
                bytes[base + 20],
                bytes[base + 21],
                bytes[base + 22],
                bytes[base + 23],
            ]);
            points.push(CuePoint {
                id,
                sample_offset,
                label: None,
            });
        }
        Ok(Self { points })
    }

    /// Serialize an optional `LIST` (`adtl`) chunk body carrying `labl` text for labeled cue points.
    pub fn to_adtl_list_bytes(&self) -> Result<Option<Vec<u8>>> {
        let labeled: Vec<&CuePoint> = self.points.iter().filter(|p| p.label.is_some()).collect();
        if labeled.is_empty() {
            return Ok(None);
        }
        let mut out = Vec::with_capacity(64);
        out.extend_from_slice(&ADTL_ID);
        for pt in labeled {
            if let Some(label) = &pt.label {
                let mut payload = Vec::with_capacity(4 + label.len() + 1);
                payload.extend_from_slice(&pt.id.to_le_bytes());
                payload.extend_from_slice(label.as_bytes());
                payload.push(0); // NUL-terminated label text
                write_chunk(&mut out, LABL_ID, &payload)?;
            }
        }
        Ok(Some(out))
    }

    /// Merge `labl` labels from a `LIST` chunk body (ignored if list type is not `adtl`).
    pub fn apply_adtl_list_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        if bytes.len() < 4 || bytes[0..4] != ADTL_ID {
            return Ok(());
        }
        let mut pos = 4usize;
        while pos + 8 <= bytes.len() {
            let id = [bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]];
            let size = u32::from_le_bytes([
                bytes[pos + 4],
                bytes[pos + 5],
                bytes[pos + 6],
                bytes[pos + 7],
            ]) as usize;
            pos += 8;
            let end = pos.saturating_add(size).min(bytes.len());
            if id == LABL_ID && end >= pos + 4 {
                let cue_id = u32::from_le_bytes([
                    bytes[pos],
                    bytes[pos + 1],
                    bytes[pos + 2],
                    bytes[pos + 3],
                ]);
                let raw_text = &bytes[pos + 4..end];
                let nul = raw_text
                    .iter()
                    .position(|&b| b == 0)
                    .unwrap_or(raw_text.len());
                let label = String::from_utf8_lossy(&raw_text[..nul]).into_owned();
                if let Some(pt) = self.points.iter_mut().find(|p| p.id == cue_id) {
                    pt.label = Some(label);
                }
            }
            pos = end + (size & 1);
        }
        Ok(())
    }
}
