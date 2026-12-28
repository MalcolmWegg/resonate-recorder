use std::fs;
use std::path::PathBuf;

use rr_intelligence::{export_transcript_files, TakeTranscript, TranscriptSegment};

#[test]
fn a_transcript_becomes_subtitles_and_a_text_with_timecode() {
    let dir = std::env::temp_dir().join(format!("rr_words_{}", uuid::Uuid::new_v4().simple()));
    let said = |start_sec: f64, end_sec: f64, timecode: &str, text: &str| TranscriptSegment {
        start_sec,
        end_sec,
        timecode: timecode.into(),
        text: text.into(),
        confidence: 0.9,
        words: vec![],
    };
    let take = TakeTranscript::from_segments(
        "take-1",
        "S001",
        "42A",
        1,
        PathBuf::from("42A_T01.WAV"),
        "base.en",
        "en",
        vec![
            said(1.0, 3.5, "01:18:25:00", "Do not open the vault door yet."),
            said(4.0, 6.2, "01:18:28:00", "Sarah check the perimeter roof."),
        ],
    );
    let (srt, txt) = export_transcript_files(&take, &dir, "42A_T01").unwrap();
    let srt = fs::read_to_string(srt).unwrap();
    assert!(srt.contains("00:00:01,000 --> 00:00:03,500"));
    assert!(srt.contains("vault door"));
    let txt = fs::read_to_string(txt).unwrap();
    assert!(txt.contains("01:18:25:00"));
    let _ = fs::remove_dir_all(&dir);
}
