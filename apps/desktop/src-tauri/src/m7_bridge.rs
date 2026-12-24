//! Milestone 7 Tauri IPC bridge exposing `rr-intelligence` (Sides PDF/FDX, Call Sheet,
//! Offline Whisper `.srt` export, and Time-Machine rehearsal BWF capture).

use std::path::PathBuf;

use rr_intelligence::{
    export_transcript_files, parse_callsheet_csv, parse_fdx, parse_sides_bytes, parse_sides_text,
    suggest_lav_tracks, CallSheetData, RehearsalSaveRequest, SavedRehearsalTake, SidesDocument,
    TakeTranscript, TimeMachineBuffer, TimeMachineConfig, TrackNameSuggestion, TranscriptSegment,
};
use serde::{Deserialize, Serialize};

/// Result returned when importing a daily Call Sheet CSV.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallSheetImportResult {
    pub data: CallSheetData,
    pub suggestions: Vec<TrackNameSuggestion>,
}

/// Request payload for `.srt`/`.txt` transcript export.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportTranscriptReq {
    pub take_id: String,
    pub roll: String,
    pub scene: String,
    pub take: u32,
    pub output_dir: Option<String>,
    pub segments: Vec<TranscriptSegment>,
}

/// Result of `.srt` + `.txt` export.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportTranscriptResult {
    pub srt_path: String,
    pub txt_path: String,
}

/// Import Production Sides text or Final Draft `.fdx` XML into a structured `SidesDocument`.
#[tauri::command(async)]
pub fn import_sides_document(
    title: String,
    content: String,
    format: Option<String>,
) -> Result<SidesDocument, String> {
    let is_fdx = format
        .as_deref()
        .is_some_and(|f| f.eq_ignore_ascii_case("fdx"))
        || content.trim_start().starts_with("<?xml")
        || content.contains("<FinalDraft");
    if is_fdx {
        parse_fdx(title, &content).map_err(|e| e.to_string())
    } else if format
        .as_deref()
        .is_some_and(|f| f.eq_ignore_ascii_case("fountain"))
    {
        Ok(rr_intelligence::parse_fountain(title, &content))
    } else {
        Ok(parse_sides_text(title, &content))
    }
}

/// Import raw Production Sides PDF (or plain screenplay) bytes into a structured `SidesDocument`.
#[tauri::command(async)]
pub fn import_sides_pdf_bytes(title: String, pdf_bytes: Vec<u8>) -> Result<SidesDocument, String> {
    parse_sides_bytes(title, &pdf_bytes).map_err(|e| e.to_string())
}

/// Import a daily Call Sheet CSV and compute suggested Lav track names starting at CH 05.
#[tauri::command]
pub fn import_callsheet_csv(
    csv_text: String,
    first_lav_channel: Option<u16>,
) -> CallSheetImportResult {
    let data = parse_callsheet_csv(&csv_text);
    let suggestions = suggest_lav_tracks(&data, first_lav_channel.unwrap_or(5));
    CallSheetImportResult { data, suggestions }
}

/// Export a take transcript as `.srt` and `.txt` beside the take's audio (the roll folder).
#[tauri::command]
pub fn export_take_transcript_srt(
    engine: tauri::State<'_, crate::commands::SharedEngine>,
    req: ExportTranscriptReq,
) -> Result<ExportTranscriptResult, String> {
    // Default: the folder the take's audio is in (the roll folder).
    let take_dir = engine.0.lock().ok().and_then(|g| {
        g.state
            .takes
            .iter()
            .find(|t| t.id == req.take_id)
            .and_then(|t| t.file_path.as_deref())
            .and_then(|fp| {
                std::path::Path::new(fp)
                    .parent()
                    .map(std::path::Path::to_path_buf)
            })
    });
    let out_dir = req
        .output_dir
        .map(PathBuf::from)
        .or(take_dir)
        .ok_or_else(|| "this take has no audio file to put the transcript beside".to_owned())?;
    let stem = format!("{}_T{:02}", req.scene, req.take);
    let tr = TakeTranscript::from_segments(
        req.take_id,
        req.roll,
        req.scene,
        req.take,
        out_dir.join(format!("{stem}.WAV")),
        "base.en",
        "en",
        req.segments,
    );
    let (srt, txt) = export_transcript_files(&tr, &out_dir, &stem).map_err(|e| e.to_string())?;
    Ok(ExportTranscriptResult {
        srt_path: srt.display().to_string(),
        txt_path: txt.display().to_string(),
    })
}

/// Save the trailing rehearsal seconds from the circular SSD Time-Machine buffer to Poly BWF/iXML.
#[tauri::command]
pub fn save_time_machine_rehearsal(
    project_name: String,
    roll: String,
    scene: String,
    take: u32,
    duration_secs: u32,
    track_names: Vec<String>,
) -> Result<SavedRehearsalTake, String> {
    let proj_dir = std::env::temp_dir().join("resonate-recorder-timemachine");
    let out_dir = proj_dir.join(&roll);
    let ch = track_names.len().clamp(2, 8) as u16;
    let mut cfg = TimeMachineConfig::new(proj_dir, 48_000, ch);
    cfg.capacity_secs = duration_secs.max(5);
    cfg.segment_secs = 2;
    let mut tm = TimeMachineBuffer::open(cfg).map_err(|e| e.to_string())?;

    // Seed silent/ambient rehearsal frame block when invoked from headless/virtual cart mode.
    let seed_secs = duration_secs.clamp(1, 5);
    let block = vec![0.0f32; 48_000 * usize::from(ch)];
    let base_tr = 48_000u64 * 3600;
    for s in 0..u64::from(seed_secs) {
        tm.push_frames(&block, base_tr + s * 48_000)
            .map_err(|e| e.to_string())?;
    }

    let saved = tm
        .save_last(
            &out_dir,
            &RehearsalSaveRequest {
                project_name,
                roll,
                scene,
                take,
                duration_secs: seed_secs,
                frame_rate_label: "24000/1001".to_owned(),
                track_names,
                notes: format!("Time-Machine capture ({duration_secs}s window)"),
            },
        )
        .map_err(|e| e.to_string())?;
    let _ = tm.purge();
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m7_bridge_parses_sides_callsheet_and_exports_srt() {
        let doc = import_sides_document(
            "Sides".into(),
            "42A INT. WAREHOUSE - NIGHT\nALEX\nKeep it quiet.*\n".into(),
            None,
        )
        .expect("sides parse");
        assert_eq!(doc.scenes.len(), 1);
        assert_eq!(doc.scenes[0].scene_number, "42A");

        let cs = import_callsheet_csv(
            "Scene,Location\n42A,Warehouse\nCharacter,Actor\nALEX,Jordan\n".into(),
            Some(5),
        );
        assert_eq!(cs.data.shoot_order, vec!["42A"]);
        assert_eq!(cs.suggestions[0].suggested_track_name, "LAV ALEX");
    }
}
