//! EBU Tech 3285 v2 Broadcast Audio Extension (`bext`) chunk serialization and parsing.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::{BwfError, Result};
use crate::ixml::IxmlMetadata;
use crate::samples::SampleFormat;
pub use crate::sound_devices::{format_sound_devices_description, parse_sound_devices_description};

/// Fixed byte length of the EBU Tech 3285 v2 BEXT header before `CodingHistory`.
pub const BEXT_FIXED_SIZE: usize = 602;
/// Default originator string written to `bext.Originator`.
pub const DEFAULT_ORIGINATOR: &str = "RESONATE RECORDER";
/// Default BWF specification version (`2` = EBU Tech 3285 v2).
pub const BWF_VERSION_2: u16 = 2;

/// EBU Tech 3285 v2 `bext` chunk payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BextChunk {
    /// Free-form ASCII description (max 256 bytes); holds Sound Devices `s*` dual-metadata tags.
    pub description: String,
    /// Originating application/system name (max 32 bytes).
    pub originator: String,
    /// Unique device/originator reference (max 32 bytes).
    pub originator_reference: String,
    /// Origination date in `YYYY-MM-DD` UTC format (10 bytes).
    pub origination_date: String,
    /// Origination time in `HH:MM:SS` UTC format (8 bytes).
    pub origination_time: String,
    /// Absolute sample count since midnight of the first sample in the file.
    pub time_reference: u64,
    /// BWF version (`2` for EBU Tech 3285 v2).
    pub version: u16,
    /// 64-byte SMPTE UMID (zero-filled if unused).
    #[serde(
        serialize_with = "serialize_umid",
        deserialize_with = "deserialize_umid"
    )]
    pub umid: [u8; 64],
    /// Integrated loudness value in `0.01 LUFS` (0 or `0x7FFF` if unspecified).
    pub loudness_value: i16,
    /// Loudness range (LRA) in `0.01 LU`.
    pub loudness_range: i16,
    /// Maximum true-peak level in `0.01 dBTP`.
    pub max_true_peak_level: i16,
    /// Maximum momentary loudness in `0.01 LUFS`.
    pub max_momentary_loudness: i16,
    /// Maximum short-term loudness in `0.01 LUFS`.
    pub max_short_term_loudness: i16,
    /// Variable-length CRLF-terminated ASCII coding history lines.
    pub coding_history: String,
}

impl Default for BextChunk {
    fn default() -> Self {
        Self {
            description: String::new(),
            originator: DEFAULT_ORIGINATOR.to_owned(),
            originator_reference: "RESONATE-0001".to_owned(),
            origination_date: "1970-01-01".to_owned(),
            origination_time: "00:00:00".to_owned(),
            time_reference: 0,
            version: BWF_VERSION_2,
            umid: [0u8; 64],
            loudness_value: 0,
            loudness_range: 0,
            max_true_peak_level: 0,
            max_momentary_loudness: 0,
            max_short_term_loudness: 0,
            coding_history: String::new(),
        }
    }
}

impl BextChunk {
    /// Compute `TimeReference` sample count since midnight from wall-clock/timecode components.
    pub fn time_reference_from_hms(
        hours: u32,
        minutes: u32,
        seconds: u32,
        fractional_seconds: f64,
        sample_rate: u32,
    ) -> u64 {
        let whole_secs = (hours as u64)
            .saturating_mul(3600)
            .saturating_add((minutes as u64).saturating_mul(60))
            .saturating_add(seconds as u64);
        let frac = fractional_seconds.clamp(0.0, 0.999_999_999);
        let frac_samples = (frac * sample_rate as f64).floor() as u64;
        whole_secs
            .saturating_mul(sample_rate as u64)
            .saturating_add(frac_samples)
    }

    /// Format a single CRLF-terminated EBU Tech 3285 `CodingHistory` line.
    #[allow(clippy::too_many_arguments)]
    pub fn format_coding_history_line(
        format: SampleFormat,
        sample_rate: u32,
        channels: u16,
        recorder_id: &str,
        date: &str,
        time: &str,
        counter: u16,
        timezone: &str,
        event_tag: Option<&str>,
    ) -> String {
        let mode = match channels {
            1 => "MONO",
            2 => "STEREO",
            _ => "MULTI",
        };
        let alg = format.coding_history_alg();
        let bits = format.bits_per_sample();
        let mut line = format!(
            "A={alg},F={sample_rate},W={bits},M={mode},T={recorder_id},{date},{time},{counter:04},{timezone}"
        );
        if let Some(tag) = event_tag {
            if !tag.is_empty() {
                line.push(',');
                line.push_str(tag);
            }
        }
        line.push_str("\r\n");
        line
    }

    /// Append a line to `coding_history`, normalizing its CRLF line ending.
    pub fn append_coding_history(&mut self, line: &str) {
        if !self.coding_history.is_empty() && !self.coding_history.ends_with("\r\n") {
            self.coding_history.push_str("\r\n");
        }
        self.coding_history
            .push_str(line.trim_end_matches(['\r', '\n']));
        self.coding_history.push_str("\r\n");
    }

    /// Populate `description` with Sound Devices-compatible `s*` dual-metadata lines (`<= 256` bytes).
    pub fn set_sound_devices_description(&mut self, ixml: &IxmlMetadata, filename: Option<&str>) {
        self.description = format_sound_devices_description(ixml, filename);
    }

    /// Serialize to EBU Tech 3285 v2 byte layout (602-byte fixed header + `CodingHistory`).
    pub fn to_bytes(&self) -> Vec<u8> {
        let hist_bytes = sanitize_ascii_bytes(&self.coding_history);
        let mut out = vec![0u8; BEXT_FIXED_SIZE + hist_bytes.len()];
        write_ascii_padded(&mut out[0..256], &self.description);
        write_ascii_padded(&mut out[256..288], &self.originator);
        write_ascii_padded(&mut out[288..320], &self.originator_reference);
        write_ascii_padded(&mut out[320..330], &self.origination_date);
        write_ascii_padded(&mut out[330..338], &self.origination_time);

        let low = (self.time_reference & 0xFFFF_FFFF) as u32;
        let high = (self.time_reference >> 32) as u32;
        out[338..342].copy_from_slice(&low.to_le_bytes());
        out[342..346].copy_from_slice(&high.to_le_bytes());
        out[346..348].copy_from_slice(&self.version.to_le_bytes());
        out[348..412].copy_from_slice(&self.umid);
        out[412..414].copy_from_slice(&self.loudness_value.to_le_bytes());
        out[414..416].copy_from_slice(&self.loudness_range.to_le_bytes());
        out[416..418].copy_from_slice(&self.max_true_peak_level.to_le_bytes());
        out[418..420].copy_from_slice(&self.max_momentary_loudness.to_le_bytes());
        out[420..422].copy_from_slice(&self.max_short_term_loudness.to_le_bytes());
        out[BEXT_FIXED_SIZE..].copy_from_slice(&hist_bytes);
        out
    }

    /// Parse an EBU Tech 3285 v0/v1/v2 `bext` chunk payload.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < BEXT_FIXED_SIZE {
            return Err(BwfError::InvalidMetadata(format!(
                "bext chunk too short: {} bytes (minimum {BEXT_FIXED_SIZE})",
                bytes.len()
            )));
        }
        let low = u32::from_le_bytes([bytes[338], bytes[339], bytes[340], bytes[341]]) as u64;
        let high = u32::from_le_bytes([bytes[342], bytes[343], bytes[344], bytes[345]]) as u64;
        let mut umid = [0u8; 64];
        umid.copy_from_slice(&bytes[348..412]);
        let hist_raw = &bytes[BEXT_FIXED_SIZE..];
        let hist_end = hist_raw
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(hist_raw.len());

        Ok(Self {
            description: read_ascii_trimmed(&bytes[0..256]),
            originator: read_ascii_trimmed(&bytes[256..288]),
            originator_reference: read_ascii_trimmed(&bytes[288..320]),
            origination_date: read_ascii_trimmed(&bytes[320..330]),
            origination_time: read_ascii_trimmed(&bytes[330..338]),
            time_reference: low | (high << 32),
            version: u16::from_le_bytes([bytes[346], bytes[347]]),
            umid,
            loudness_value: i16::from_le_bytes([bytes[412], bytes[413]]),
            loudness_range: i16::from_le_bytes([bytes[414], bytes[415]]),
            max_true_peak_level: i16::from_le_bytes([bytes[416], bytes[417]]),
            max_momentary_loudness: i16::from_le_bytes([bytes[418], bytes[419]]),
            max_short_term_loudness: i16::from_le_bytes([bytes[420], bytes[421]]),
            coding_history: String::from_utf8_lossy(&hist_raw[..hist_end]).into_owned(),
        })
    }
}

fn sanitize_ascii_bytes(s: &str) -> Vec<u8> {
    s.bytes()
        .map(|b| {
            if b == b'\r' || b == b'\n' || (0x20..=0x7E).contains(&b) {
                b
            } else {
                b'?'
            }
        })
        .collect()
}

fn write_ascii_padded(dst: &mut [u8], value: &str) {
    let bytes = sanitize_ascii_bytes(value);
    let n = bytes.len().min(dst.len());
    dst[..n].copy_from_slice(&bytes[..n]);
}

fn read_ascii_trimmed(src: &[u8]) -> String {
    let end = src.iter().position(|&b| b == 0).unwrap_or(src.len());
    String::from_utf8_lossy(&src[..end]).trim_end().to_owned()
}

fn serialize_umid<S: Serializer>(umid: &[u8; 64], ser: S) -> std::result::Result<S::Ok, S::Error> {
    ser.serialize_bytes(umid)
}

fn deserialize_umid<'de, D: Deserializer<'de>>(de: D) -> std::result::Result<[u8; 64], D::Error> {
    let bytes = Vec::<u8>::deserialize(de)?;
    if bytes.len() != 64 {
        return Err(serde::de::Error::invalid_length(bytes.len(), &"64 bytes"));
    }
    let mut out = [0u8; 64];
    out.copy_from_slice(&bytes);
    Ok(out)
}
