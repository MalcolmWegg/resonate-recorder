//! Configuration struct for BWF/RF64 streaming writers.

use crate::bext::BextChunk;
use crate::cue::CueChunk;
use crate::header::DEFAULT_JUNK_SIZE;
use crate::ixml::IxmlMetadata;
use crate::rf64::RF64_THRESHOLD_BYTES;
use crate::riff::WavFormat;

/// Configuration for [`crate::BwfWriter`] and [`crate::MonoBwfWriter`].
#[derive(Debug, Clone)]
pub struct WriterConfig {
    /// Audio format (channels, sample rate, bit depth, channel mask).
    pub format: WavFormat,
    /// EBU Tech 3285 v2 BEXT metadata.
    pub bext: BextChunk,
    /// iXML 2.10 production metadata.
    pub ixml: IxmlMetadata,
    /// Optional WAV `cue ` markers (e.g., pre-roll `REC START` cue).
    pub cues: Option<CueChunk>,
    /// Start directly as RF64 from file creation (recommended for long takes / >4 GiB expected).
    pub force_rf64: bool,
    /// Reserved `JUNK` chunk bytes for in-place metadata re-tagging (default `4096`).
    pub junk_size_bytes: u32,
    /// Interval between crash-safe header flushes + `fsync` (default `5` seconds).
    pub flush_interval_secs: u64,
    /// Byte threshold for automatic RIFF -> RF64 upgrade (default `u32::MAX`).
    pub rf64_threshold_bytes: u64,
    /// Automatically populate `bext.Description` with Sound Devices `s*` tags when empty.
    pub populate_sound_devices_description: bool,
    /// Fail if there is already a file of that name, instead of replacing it (default `false`).
    /// The file system decides, so letter case, accents and other programs cannot fool it.
    pub never_overwrite: bool,
}

impl WriterConfig {
    /// Create a default configuration with film standards (`4096` JUNK, `5s` flush, Sound Devices tags).
    pub fn new(format: WavFormat, bext: BextChunk, ixml: IxmlMetadata) -> Self {
        Self {
            format,
            bext,
            ixml,
            cues: None,
            force_rf64: false,
            junk_size_bytes: DEFAULT_JUNK_SIZE,
            flush_interval_secs: 5,
            rf64_threshold_bytes: RF64_THRESHOLD_BYTES,
            populate_sound_devices_description: true,
            never_overwrite: false,
        }
    }
}
