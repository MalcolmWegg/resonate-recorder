//! `rr-intelligence` — Milestone 7 Signature Differentiators (strictly non-RT):
//! - Offline Take Intelligence (`whisper.cpp` background worker, DPC > 1ms auto-pause,
//!   Q54 Studio NDA project-only persistence, Q55 roll-scoped full-text search, `.srt`/`.txt` export)
//! - Production PDF Sides (2-up, watermark strip, revision `*`/color), Final Draft `.fdx`,
//!   Call Sheet CSV importer, Q51 Dual Dialogue, Q52 Pinned Script Sound Cues, Live Auto-Follow
//!   with NEXT speaker pulse, and Post-Record Line-to-Take playback links
//! - Real-Time Mix Guardian QC Radar (RF hits, 25 Hz wind rumble, 60/120 Hz HVAC hum, `Ø PHASE`)
//! - Time-Machine Rolling SSD Rehearsal Buffer (5–15 min circular scratch -> Poly BWF/iXML WAV)

pub mod callsheet;
pub mod error;
pub mod mix_guardian;
mod mix_guardian_dsp;
pub mod pdf_extract;
mod pdf_fonts;
pub mod pdf_layout;
mod pdf_layout_lines;
pub mod script_follow;
mod sides_blocks;
mod sides_clean;
pub mod sides_fdx;
pub mod sides_fountain;
pub mod sides_model;
pub mod sides_parser;
pub mod sides_sync;
mod sides_text_dual;
pub mod time_machine;
pub mod transcript;
pub mod whisper;
pub mod whisper_json;

pub use callsheet::{parse_callsheet_csv, suggest_lav_tracks};
pub use error::{IntelligenceError, Result};
pub use mix_guardian::{MixGuardianAnalyzer, MixGuardianConfig, QcIssueKind, QcMarker, QcSeverity};
pub use pdf_extract::{extract_pdf_text, ExtractedPdfText};
pub use script_follow::{spoken_words, FollowPosition, ScriptFollower, ScriptLine};
pub use sides_fdx::parse_fdx;
pub use sides_fountain::{looks_like_fountain, parse_fountain};
pub use sides_model::{
    normalize_scene_key, CallSheetData, CastEntry, CharacterTrackMap, DialogueBlock, LineTakeBadge,
    PinnedScriptCue, RevisionColor, ScriptElement, SidesDocument, SidesScene, TrackBinding,
    TrackNameSuggestion,
};
pub use sides_parser::{parse_sides_bytes, parse_sides_text};
pub use sides_sync::{
    auto_match_character_tracks, link_transcript_to_sides, load_pinned_cues_nda,
    save_pinned_cues_nda, AutoFollowEngine, AutoFollowState, NextSpeakerHint,
};
pub use time_machine::{
    RehearsalSaveRequest, SavedRehearsalTake, TimeMachineBuffer, TimeMachineConfig,
    MAX_CAPACITY_SECS, MIN_CAPACITY_SECS,
};
pub use transcript::{
    export_transcript_files, format_srt_timestamp, load_project_transcripts,
    resolve_intelligence_dir, save_transcript_nda, TakeTranscript, TranscriptSearchHit,
    TranscriptSearchIndex, TranscriptSegment, TranscriptWord,
};
pub use whisper::{
    offset_timecode_approx, parse_whisper_timestamped_lines, DeterministicTranscriptBackend,
    TranscriptOutcome, TranscriptWorker, TranscriptionBackend, TranscriptionJob, WhisperCliBackend,
    DPC_PAUSE_THRESHOLD_US,
};
pub use whisper_json::parse_whisper_full_json;

/// Return the canonical crate identifier.
pub fn crate_name() -> &'static str {
    "rr-intelligence"
}
