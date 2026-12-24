//! `rr-bwf` — Spec-compliant Polyphonic & Monophonic BWF WAV / RF64 reader, writer,
//! EBU Tech 3285 v2 BEXT + iXML 2.10 metadata engine, crash recovery, and atomic re-tagging.

pub mod atomic_io;
mod background_sync;
pub mod bext;
pub mod crash_recovery;
pub mod cue;
pub mod error;
pub mod header;
pub mod ixml;
pub mod ixml_parser;
pub mod mono_writer;
pub mod reader;
pub mod reader_parse;
pub mod retag;
pub mod rf64;
pub mod riff;
pub mod samples;
pub mod sanitize;
pub mod sound_devices;
pub mod writer;
pub mod writer_config;

pub use bext::{
    format_sound_devices_description, parse_sound_devices_description, BextChunk, BEXT_FIXED_SIZE,
    BWF_VERSION_2, DEFAULT_ORIGINATOR,
};
pub use crash_recovery::{
    needs_recovery, recover_file, scan_and_recover_dir, RecoveryOptions, RecoveryReport,
};
pub use cue::{CueChunk, CuePoint, PRE_ROLL_MARKER_LABEL};
pub use error::{BwfError, Result};
pub use header::{compute_in_place_junk, DEFAULT_JUNK_SIZE, MIN_RIFF_JUNK_SIZE};
pub use ixml::{
    default_tracks, mono_file_uid, IxmlMetadata, SpeedInfo, TrackFunction, TrackInfo, DEFAULT_ROLL,
    DEFAULT_TAKE, DEFAULT_TIMECODE_RATE, IXML_NAMESPACE,
};
pub use mono_writer::MonoBwfWriter;
pub use reader::{hash_data_chunk, read_metadata, BwfMetadata, BwfReader};
pub use retag::{mark_false_take, retag_file, RetagMode, RetagUpdate};
pub use rf64::{Ds64Chunk, Ds64TableEntry, RF64_SENTINEL, RF64_THRESHOLD_BYTES};
pub use riff::{channel_mask_for_count, WavFormat, MAX_CHANNELS};
pub use samples::{decode_to_f32_into, encode_f32_into, SampleFormat};
pub use sanitize::{
    build_take_path, extended_windows_path, format_extended_windows_path_str, format_roll,
    format_take, is_windows_reserved, resolve_collision, sanitize_component, TakePathParams,
};
pub use writer::{BwfWriter, WriterConfig};
/// Alias for the polyphonic streaming BWF/RF64 WAV writer.
pub type PolyBwfWriter = BwfWriter;

/// Return the canonical crate identifier.
pub fn crate_name() -> &'static str {
    "rr-bwf"
}
