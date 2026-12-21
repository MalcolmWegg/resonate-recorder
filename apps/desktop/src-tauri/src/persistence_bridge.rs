//! Drive-resident SQLite (`take_log.sqlite`) + `project.json` persistence (`rr-storage`)
//! and offline background post-take Whisper transcription worker (`whisper-cli` + GGML models).

use std::path::{Path, PathBuf};
use std::process::Command;

use rr_intelligence::parse_whisper_full_json;
use rr_storage::{
    list_whisper_models, resolve_current_exe_paths, ProjectManifest, ProjectTakeDb, TakeRecord,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::types::{FullStateDto, TakeDto};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptReadyEvent {
    pub take_id: String,
    pub roll: String,
    pub scene: String,
    pub take: u32,
    pub text: String,
    pub model_id: String,
    /// Sentence-level segments with real times from whisper's token offsets.
    pub segments: Vec<WorkerSegment>,
}

/// One transcript segment as the frontend stores it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerSegment {
    pub start_sec: f64,
    pub end_sec: f64,
    pub timecode: String,
    pub text: String,
    pub confidence: f32,
}

/// Load persisted `project.json` and SQLite takes from `primary_dir` if present.
pub fn load_session_from_disk(state: &mut FullStateDto, primary_dir: &Path) {
    if let Ok(manifest) = ProjectManifest::load(primary_dir) {
        if !manifest.project_name.trim().is_empty() {
            state.project = manifest.project_name;
        }
        if !manifest.current_roll.trim().is_empty() {
            state.roll = manifest.current_roll;
        }
        if !manifest.current_scene.trim().is_empty() {
            state.scene = manifest.current_scene;
        }
        state.take = manifest.next_take.max(1);
        state.sample_rate = manifest.sample_rate;
        state.bit_depth = manifest.bit_depth;
        state.fps = manifest.frame_rate;
        for (i, name) in manifest.track_names.iter().enumerate() {
            if let Some(tr) = state.tracks.get_mut(i) {
                if !name.trim().is_empty() {
                    tr.name = name.clone();
                }
            }
        }
    }

    if primary_dir.join("take_log.sqlite").is_file() {
        if let Ok(db) = ProjectTakeDb::open(primary_dir) {
            if let Ok(records) = db.search_takes("", None) {
                if !records.is_empty() {
                    state.takes = records
                        .into_iter()
                        .map(|r| take_record_to_dto(r, primary_dir))
                        .collect();
                }
            }
        }
    }
}

/// Persist `project.json` atomically to `primary_dir`.
pub fn save_manifest_to_disk(state: &FullStateDto, primary_dir: &Path) {
    let manifest = ProjectManifest {
        project_name: state.project.clone(),
        production_company: String::new(),
        sound_mixer: String::new(),
        boom_operator: String::new(),
        current_roll: state.roll.clone(),
        current_scene: state.scene.clone(),
        next_take: state.take,
        sample_rate: state.sample_rate,
        bit_depth: state.bit_depth,
        frame_rate: state.fps.clone(),
        path_template: crate::recorder_meta::DESKTOP_PATH_TEMPLATE.into(),
        track_names: state.tracks.iter().map(|t| t.name.clone()).collect(),
    };
    let _ = manifest.save_atomic(primary_dir);
}

/// Remove a take's row from `take_log.sqlite` (the WAV itself is archived, never deleted).
pub fn forget_take(take_id: &str, primary_dir: &Path) -> Result<(), String> {
    let db = ProjectTakeDb::open(primary_dir).map_err(|e| format!("open take log: {e}"))?;
    db.delete_take(take_id)
        .map_err(|e| format!("remove take from log: {e}"))
}

/// Upsert one recorded or updated take into `take_log.sqlite` + refresh `project.json`.
pub fn persist_take_and_manifest(take: &TakeDto, state: &FullStateDto, primary_dir: &Path) {
    save_manifest_to_disk(state, primary_dir);
    let Ok(db) = ProjectTakeDb::open(primary_dir) else {
        return;
    };
    let sr = take.sample_rate.unwrap_or(state.sample_rate).max(1);
    let duration_frames = (take.duration_secs.max(0.0) * f64::from(sr)).round() as u64;
    let rec = TakeRecord {
        file_uid: take.id.clone(),
        roll: take.roll.clone(),
        scene: take.scene.clone(),
        take: format!("{:02}", take.take),
        tc_start: take.tc_start.clone(),
        tc_end: crate::tc_clock::tc_end_str(&take.tc_start, &state.fps, sr, duration_frames),
        duration_frames,
        sample_rate: sr,
        channels: take.track_count as u16,
        circled: take.circled,
        wild_track: take.wild_track,
        false_take: take.false_take,
        notes: take.notes.clone(),
        relative_path: take
            .file_path
            .clone()
            .unwrap_or_else(|| take.filename.clone()),
        sha256_hex: take.sha256.clone().unwrap_or_default(),
        verified_mirror: take.mirror_verified == Some(true),
    };
    let _ = db.upsert_take(&rec);
}

fn take_record_to_dto(r: TakeRecord, primary_dir: &Path) -> TakeDto {
    let take_num = r.take.trim_start_matches('T').parse::<u32>().unwrap_or(1);
    let dur_secs = if r.sample_rate > 0 {
        r.duration_frames as f64 / f64::from(r.sample_rate)
    } else {
        0.0
    };
    let rel_path = Path::new(&r.relative_path);
    let resolved = if rel_path.is_absolute() {
        rel_path.to_path_buf()
    } else {
        primary_dir.join(rel_path)
    };
    let filename = resolved
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| format!("{}_T{:02}.WAV", r.scene, take_num));
    TakeDto {
        id: r.file_uid,
        scene: r.scene,
        take: take_num,
        roll: r.roll,
        tc_start: r.tc_start,
        duration_secs: dur_secs,
        duration_tc: crate::tc_clock::format_duration_hms(dur_secs),
        track_count: usize::from(r.channels),
        circled: r.circled,
        wild_track: r.wild_track,
        false_take: r.false_take,
        notes: r.notes,
        filename,
        file_path: Some(resolved.to_string_lossy().into_owned()),
        verified: resolved.is_file(),
        track_names: Vec::new(),
        sample_rate: (r.sample_rate > 0).then_some(r.sample_rate),
        sha256: (!r.sha256_hex.is_empty()).then_some(r.sha256_hex),
        mirror_verified: r.verified_mirror.then_some(true),
        backup_path: None,
    }
}

/// Spawn a non-blocking offline Whisper transcription worker if a GGML model + `whisper-cli` exist.
pub fn spawn_post_take_whisper_worker(
    wav_path: PathBuf,
    take_id: String,
    roll: String,
    scene: String,
    take: u32,
    tc_start: String,
    app: AppHandle,
) {
    std::thread::spawn(move || {
        let paths = resolve_current_exe_paths(None, false);
        let installed = list_whisper_models(&paths.models_dir)
            .into_iter()
            .find(|m| m.installed);
        let Some(model) = installed else {
            return;
        };
        let model_path = paths.models_dir.join(&model.filename);
        let json_base = std::env::temp_dir().join(format!("rr-whisper-{take_id}"));
        let out = Command::new("whisper-cli")
            .arg("-m")
            .arg(&model_path)
            .arg("-f")
            .arg(&wav_path)
            .args(["-np", "-ojf", "-of"])
            .arg(&json_base)
            .output();
        let json_path = json_base.with_extension("json");
        let json = std::fs::read_to_string(&json_path).unwrap_or_default();
        let _ = std::fs::remove_file(&json_path);
        let Ok(res) = out else {
            return;
        };
        if !res.status.success() {
            return;
        }
        let segments: Vec<WorkerSegment> = parse_whisper_full_json(&json, &tc_start)
            .into_iter()
            .map(|s| WorkerSegment {
                start_sec: s.start_sec,
                end_sec: s.end_sec,
                timecode: s.timecode,
                text: s.text,
                confidence: s.confidence,
            })
            .collect();
        let text = segments
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        if text.is_empty() {
            return;
        }
        let _ = app.emit(
            "transcript-ready",
            TranscriptReadyEvent {
                take_id,
                roll,
                scene,
                take,
                text,
                model_id: model.id.to_owned(),
                segments,
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_bridge::DesktopEngine;
    use std::fs;

    #[test]
    fn sqlite_and_project_manifest_round_trip() {
        let dir = std::env::temp_dir().join(format!("rr-persist-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");

        let mut engine = DesktopEngine::new();
        engine.state.project = "PERSIST_TEST".into();
        engine.state.scene = "44B".into();
        engine.state.take = 9;
        engine.state.takes.insert(0, crate::seed::test_take());
        let sample_take = engine.state.takes[0].clone();
        persist_take_and_manifest(&sample_take, &engine.state, &dir);

        let mut reloaded = DesktopEngine::new();
        load_session_from_disk(&mut reloaded.state, &dir);
        assert_eq!(reloaded.state.project, "PERSIST_TEST");
        assert_eq!(reloaded.state.scene, "44B");
        assert_eq!(reloaded.state.take, 9);
        assert_eq!(reloaded.state.takes.len(), 1);
        assert_eq!(reloaded.state.takes[0].id, sample_take.id);

        let _ = fs::remove_dir_all(&dir);
    }
}
