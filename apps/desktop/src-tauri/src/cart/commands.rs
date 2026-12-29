//! Tauri v2 command handlers bridging React IPC calls to `DesktopEngine`.

pub(crate) mod always_record;
pub(crate) use always_record::reconfigure_always_record;

pub(crate) mod devices;
pub(crate) use devices::reopen_audio_device;

use std::sync::{Arc, Mutex};

use rr_diagnostics::PreflightReport;
use tauri::State;

use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::{FullStateDto, ReportExportResultDto};
use crate::playback::playback_bridge::PlaybackStatusDto;
use crate::script::report_bridge::{run_cart_preflight, save_roll_report};
use crate::script::transcribe_queue::{enqueue, TranscribeJob};
use crate::takes::recorder_bridge::StoragePathsDto;

pub struct SharedEngine(pub Arc<Mutex<DesktopEngine>>);

pub(crate) fn lock_engine<'a>(
    shared: &'a State<'_, SharedEngine>,
) -> Result<std::sync::MutexGuard<'a, DesktopEngine>, String> {
    // Also STOP comes through here: a fault somewhere else must not refuse it.
    Ok(crate::system::stay_alive::lock(&shared.0))
}

/// Start SHA-256 / mirror verification for a take that was just finished.
/// Everything that follows a STOP, whoever pressed it.
pub(crate) fn after_stop(
    engine: &Arc<Mutex<DesktopEngine>>,
    guard: &DesktopEngine,
    newest_before: Option<String>,
) {
    spawn_verify_if_new(engine, guard, newest_before);
    if let Some(job) = TranscribeJob::for_newest(&guard.state) {
        enqueue(job, Arc::clone(engine));
    }
}

fn spawn_verify_if_new(
    engine: &Arc<Mutex<DesktopEngine>>,
    guard: &DesktopEngine,
    newest_before: Option<String>,
) {
    let newest = guard.state.takes.first().map(|t| t.id.clone());
    if let Some(id) = newest.filter(|id| Some(id) != newest_before.as_ref()) {
        crate::takes::take_verify::spawn_take_verification(Arc::clone(engine), id);
    }
}

#[tauri::command]
pub fn get_full_state(engine: State<'_, SharedEngine>) -> Result<FullStateDto, String> {
    Ok(lock_engine(&engine)?.state.clone())
}

#[tauri::command]
pub fn start_record(engine: State<'_, SharedEngine>) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    guard.start_record()?;
    Ok(guard.state.clone())
}

#[tauri::command]
pub fn stop_record(engine: State<'_, SharedEngine>) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    let before = guard.state.takes.first().map(|t| t.id.clone());
    guard.stop_record()?;
    after_stop(&engine.0, &guard, before);
    Ok(guard.state.clone())
}

#[tauri::command]
pub fn mark_false_take(engine: State<'_, SharedEngine>) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    guard.mark_false_take()?;
    // Also for a take that was stopped before: the mark has to get into its files.
    if let Some(t) = guard.state.takes.first() {
        crate::takes::take_verify::spawn_take_verification(Arc::clone(&engine.0), t.id.clone());
    }
    if let Some(job) = TranscribeJob::for_newest(&guard.state) {
        enqueue(job, Arc::clone(&engine.0));
    }
    Ok(guard.state.clone())
}

#[tauri::command]
pub fn step_scene(engine: State<'_, SharedEngine>, mode: String) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    guard.step_scene(&mode)?;
    Ok(guard.state.clone())
}

#[tauri::command]
pub fn set_slate(
    engine: State<'_, SharedEngine>,
    scene: Option<String>,
    take: Option<u32>,
    roll: Option<String>,
    notes: Option<String>,
    wild_armed: Option<bool>,
) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    guard.set_slate(scene, take, roll, notes, wild_armed)?;
    Ok(guard.state.clone())
}

#[tauri::command]
pub fn set_project(engine: State<'_, SharedEngine>, name: String) -> Result<String, String> {
    let mut guard = lock_engine(&engine)?;
    guard.set_project(&name)?;
    Ok(guard.state.project.clone())
}

/// Push the UI's per-track Arm, Solo and PFL flags (index-aligned) in one call.
#[tauri::command]
pub fn sync_tracks(
    engine: State<'_, SharedEngine>,
    armed: Vec<bool>,
    solo: Vec<bool>,
    pfl: Vec<bool>,
) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    guard.sync_tracks(&armed, &solo, &pfl)?;
    Ok(guard.state.clone())
}

#[tauri::command]
pub fn set_track_arm(
    engine: State<'_, SharedEngine>,
    index: usize,
    armed: bool,
) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    guard.set_track_arm(index, armed)?;
    Ok(guard.state.clone())
}

#[tauri::command]
pub fn set_track_solo(
    engine: State<'_, SharedEngine>,
    index: usize,
    additive: bool,
) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    guard.set_track_solo(index, additive);
    Ok(guard.state.clone())
}

#[tauri::command]
pub fn clear_all_clips(
    channel: Option<usize>,
    engine: State<'_, SharedEngine>,
) -> Result<(), String> {
    lock_engine(&engine)?.clear_clips(channel);
    Ok(())
}

#[tauri::command]
pub fn toggle_tone(engine: State<'_, SharedEngine>) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    guard.toggle_tone();
    Ok(guard.state.clone())
}

#[tauri::command]
pub fn request_ui_close(engine: State<'_, SharedEngine>) -> Result<bool, String> {
    let mut guard = lock_engine(&engine)?;
    guard.check_ui_close()?;
    Ok(true)
}

#[tauri::command]
pub async fn export_report(
    engine: State<'_, SharedEngine>,
    format: String,
    roll: Option<String>,
) -> Result<ReportExportResultDto, String> {
    let (state, folders) = {
        let guard = lock_engine(&engine)?;
        (guard.state.clone(), guard.recorder.folders())
    };
    let roll = roll.unwrap_or_else(|| state.roll.clone());
    // Reads every take's header and writes to the drives: never while holding the engine.
    tauri::async_runtime::spawn_blocking(move || save_roll_report(&state, &roll, &format, &folders))
        .await
        .map_err(|e| format!("report failed: {e}"))?
}

#[tauri::command]
pub async fn run_preflight_audit(
    engine: State<'_, SharedEngine>,
) -> Result<PreflightReport, String> {
    let (state, paths, live) = {
        let guard = lock_engine(&engine)?;
        let sp = guard.get_storage_paths();
        let mut paths = vec![std::path::PathBuf::from(sp.primary_dir)];
        paths.extend(sp.backup_dir.map(std::path::PathBuf::from));
        let live = crate::script::report_bridge::LiveAudioFacts {
            buffer_frames: guard.audio.buffer_frames(),
            jitter_p99_us: guard.audio.live_active.then_some(guard.state.dpc_p99_us),
        };
        (guard.state.clone(), paths, live)
    };
    // Disk benchmark + probes run without the engine lock and off the window's thread.
    tauri::async_runtime::spawn_blocking(move || run_cart_preflight(&state, paths, live))
        .await
        .map_err(|e| format!("pre-flight join error: {e}"))
}

/// A window shows the spectrum.
#[tauri::command]
pub fn watch_spectrum(engine: State<'_, SharedEngine>) -> Result<(), String> {
    lock_engine(&engine)?.meters.spectrum_is_shown();
    Ok(())
}

#[tauri::command]
pub fn set_meter_ballistics(
    engine: State<'_, SharedEngine>,
    decay_db_per_sec: f32,
    peak_hold_secs: f32,
) -> Result<(), String> {
    lock_engine(&engine)?.set_meter_ballistics(decay_db_per_sec, peak_hold_secs);
    Ok(())
}

#[tauri::command]
pub fn get_storage_paths(engine: State<'_, SharedEngine>) -> Result<StoragePathsDto, String> {
    Ok(lock_engine(&engine)?.get_storage_paths())
}

#[tauri::command]
pub async fn play_take(
    engine: State<'_, SharedEngine>,
    file_path: String,
    offset_secs: Option<f64>,
    solo_track: Option<usize>,
) -> Result<PlaybackStatusDto, String> {
    let shared = Arc::clone(&engine.0);
    let offset = offset_secs.unwrap_or(0.0);
    tauri::async_runtime::spawn_blocking(move || {
        crate::playback::playback_bridge::play_take(&shared, &file_path, offset, solo_track)
    })
    .await
    .map_err(|e| format!("play_take join error: {e}"))?
}

#[tauri::command]
pub fn stop_playback(engine: State<'_, SharedEngine>) -> Result<(), String> {
    lock_engine(&engine)?.stop_playback();
    Ok(())
}

#[tauri::command]
pub fn set_track_name(
    engine: State<'_, SharedEngine>,
    index: usize,
    name: String,
) -> Result<(), String> {
    let mut guard = lock_engine(&engine)?;
    crate::takes::take_ops_bridge::set_track_name_state(&mut guard.state, index, name)
}

#[tauri::command]
pub fn set_track_input_source(
    engine: State<'_, SharedEngine>,
    index: usize,
    input_source: i64,
) -> Result<(), String> {
    let route = crate::audio::input_route::from_wire(input_source);
    let mut guard = lock_engine(&engine)?;
    if guard.is_recording() && guard.state.tracks.get(index).is_some_and(|t| t.armed) {
        return Err("Live-Roll Lock: cannot re-patch an armed track while recording".into());
    }
    guard.patch_track(index, route)
}

#[tauri::command]
pub fn retag_take_metadata(
    engine: State<'_, SharedEngine>,
    req: crate::takes::take_ops_bridge::RetagTakeReq,
) -> Result<String, String> {
    let mut guard = lock_engine(&engine)?;
    let take = crate::takes::take_ops_bridge::edit_take(&mut guard.state, req)?;
    // Persist the edit so the take list and reports match the file after a restart.
    let pdir = std::path::PathBuf::from(guard.recorder_primary_dir());
    crate::takes::persistence_bridge::persist_take_and_manifest(&take, &guard.state, &pdir);
    let msg = if guard.is_recording() {
        format!("{} saved, its file follows after STOP", take.filename)
    } else {
        format!("{} saved, tagging its file", take.filename)
    };
    // The files are written off this lock: REC, meters and timecode must not wait for a drive.
    drop(guard);
    crate::takes::take_verify::spawn_retag(Arc::clone(&engine.0), take.id);
    Ok(msg)
}

#[tauri::command]
pub fn trash_take(engine: State<'_, SharedEngine>, take_id: String) -> Result<String, String> {
    let mut guard = lock_engine(&engine)?;
    let mut roll = String::new();
    if let Some(t) = guard.state.takes.iter().find(|t| t.id == take_id) {
        roll.clone_from(&t.roll);
        let files: Vec<&str> = [&t.file_path, &t.backup_path]
            .into_iter()
            .filter_map(|p| p.as_deref())
            .collect();
        let busy = guard.recorder.still_writing(&files);
        if busy.iter().any(|d| !d.is_closed()) {
            return Err("a slow drive is still writing this take. Try again in a minute".into());
        }
    }
    let msg = crate::takes::take_ops_bridge::trash_take_on_disk(&mut guard.state, &take_id)?;
    let pdir = std::path::PathBuf::from(guard.recorder_primary_dir());
    guard.roll_changed(&roll);
    crate::takes::persistence_bridge::forget_take(&take_id, &pdir)?;
    Ok(msg)
}

#[tauri::command]
pub async fn pick_folder(title: Option<String>) -> Result<Option<String>, String> {
    let heading = title.unwrap_or_else(|| "Select Folder".to_owned());
    tauri::async_runtime::spawn_blocking(move || {
        crate::takes::take_ops_bridge::pick_folder_native(&heading)
    })
    .await
    .map_err(|e| format!("folder picker join error: {e}"))?
}

#[tauri::command]
pub fn set_pre_roll_secs(engine: State<'_, SharedEngine>, secs: u8) -> Result<u8, String> {
    let mut guard = lock_engine(&engine)?;
    if guard.is_recording() {
        return Err("Live-Roll Lock: cannot change pre-roll while recording".into());
    }
    let clamped = secs.min(15);
    guard.state.pre_roll_secs = clamped;
    Ok(clamped)
}
