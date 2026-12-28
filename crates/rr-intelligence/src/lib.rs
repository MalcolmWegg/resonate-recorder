//! `rr-intelligence`: scripts and speech. Nothing in here runs in the sound callback.
//! - Production sides from PDF (2-up, watermark strip, revision `*` and colour), Final Draft
//!   `.fdx`, Fountain and call sheet CSV, with dual dialogue (Q51)
//! - The place in the script that belongs to what was said (`script_follow`)
//! - What `whisper-cli` wrote, as timed sentences, and transcripts as `.srt` and `.txt`

pub mod callsheet;
pub mod error;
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
mod sides_text_dual;
pub mod transcript;
pub mod whisper_json;

pub use callsheet::{parse_callsheet_csv, suggest_lav_tracks};
pub use error::{IntelligenceError, Result};
pub use pdf_extract::{extract_pdf_text, ExtractedPdfText};
pub use script_follow::{spoken_words, FollowPosition, ScriptFollower, ScriptLine};
pub use sides_fdx::parse_fdx;
pub use sides_fountain::{looks_like_fountain, parse_fountain};
pub use sides_model::{
    normalize_scene_key, CallSheetData, CastEntry, DialogueBlock, LineTakeBadge, RevisionColor,
    ScriptElement, SidesDocument, SidesScene, TrackNameSuggestion,
};
pub use sides_parser::{parse_sides_bytes, parse_sides_text};
pub use transcript::{
    export_transcript_files, format_srt_timestamp, TakeTranscript, TranscriptSegment,
    TranscriptWord,
};
pub use whisper_json::parse_whisper_full_json;
