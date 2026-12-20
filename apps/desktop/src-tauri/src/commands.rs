//! Tauri v2 command handlers bridging React IPC calls to `DesktopEngine`.

use std::sync::{Arc, Mutex};

use rr_diagnostics::PreflightReport;
use tauri::State;

use crate::engine_bridge::DesktopEngine;
use crate::playback_bridge::PlaybackStatusDto;
use crate::recorder_bridge::StoragePathsDto;
use crate::report_bridge::{export_roll_report, run_cart_preflight};
use crate::types::{FullStateDto, ReportExportResultDto};

pub struct SharedEngine(pub Arc<Mutex<DesktopEngine>>);

fn lock_engine<'a>(
    shared: &'a State<'_, SharedEngine>,
) -> Result<std::sync::MutexGuard<'a, DesktopEngine>, String> {
    shared
        .0
        .lock()
        .map_err(|_| "engine state lock poisoned".to_owned())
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
pub fn stop_record(
    app: tauri::AppHandle,
    engine: State<'_, SharedEngine>,
) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    guard.stop_record()?;
    if let Some(latest) = guard.state.takes.first() {
        if let Some(ref fp) = latest.file_path {
            crate::persistence_bridge::spawn_post_take_whisper_worker(
                std::path::PathBuf::from(fp),
                latest.id.clone(),
                latest.roll.clone(),
                latest.scene.clone(),
                latest.take,
                app,
            );
        }
    }
    Ok(guard.state.clone())
}

#[tauri::command]
pub fn mark_false_take(engine: State<'_, SharedEngine>) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    guard.mark_false_take()?;
    Ok(guard.state.clone())
}

#[tauri::command]
pub fn step_scene(engine: State<'_, SharedEngine>, mode: String) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    guard.step_scene(&mode);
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
    if let Some(s) = scene {
        guard.state.scene = s;
    }
    if let Some(t) = take {
        guard.state.take = t.max(1);
    }
    if let Some(r) = roll {
        guard.state.roll = r;
    }
    if let Some(n) = notes {
        guard.state.notes = n;
    }
    if let Some(w) = wild_armed {
        guard.state.wild_armed = w;
    }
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
pub fn clear_all_clips(engine: State<'_, SharedEngine>) -> Result<(), String> {
    lock_engine(&engine)?.clear_all_clips();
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
pub fn export_report(
    engine: State<'_, SharedEngine>,
    format: String,
) -> Result<ReportExportResultDto, String> {
    let guard = lock_engine(&engine)?;
    export_roll_report(&guard.state, &format)
}

#[tauri::command]
pub fn run_preflight_audit(engine: State<'_, SharedEngine>) -> Result<PreflightReport, String> {
    let guard = lock_engine(&engine)?;
    Ok(run_cart_preflight(&guard.state))
}

#[tauri::command]
pub async fn list_audio_devices(
    engine: State<'_, SharedEngine>,
) -> Result<crate::audio_io::AudioDeviceListDto, String> {
    let (a_in, a_out, live, msg) = {
        let guard = lock_engine(&engine)?;
        guard.audio.device_status_tuple()
    };
    tauri::async_runtime::spawn_blocking(move || {
        crate::audio_io::enumerate_cpal_devices(a_in, a_out, live, msg)
    })
    .await
    .map_err(|e| format!("audio device scan failed: {e}"))
}

#[tauri::command]
pub async fn select_audio_device(
    engine: State<'_, SharedEngine>,
    input_id: String,
    output_id: String,
) -> Result<crate::audio_io::AudioDeviceListDto, String> {
    let eng = std::sync::Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = eng.lock().map_err(|_| "DesktopEngine mutex poisoned".to_owned())?;
        guard.audio.select_devices(&input_id, &output_id)
    })
    .await
    .map_err(|e| format!("select audio device join error: {e}"))?
}

#[tauri::command]
pub fn set_audio_format(
    engine: State<'_, SharedEngine>,
    sample_rate: u32,
    bit_depth: u16,
    fps: String,
) -> Result<(), String> {
    let mut guard = lock_engine(&engine)?;
    if matches!(sample_rate, 44100 | 48000 | 96000 | 192000) {
        guard.state.sample_rate = sample_rate;
    }
    if matches!(bit_depth, 16 | 24 | 32) {
        guard.state.bit_depth = bit_depth;
    }
    if !fps.trim().is_empty() {
        guard.state.fps = fps;
    }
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
pub fn set_storage_paths(
    engine: State<'_, SharedEngine>,
    primary_dir: String,
    backup_dir: Option<String>,
) -> Result<StoragePathsDto, String> {
    lock_engine(&engine)?.set_storage_paths(primary_dir, backup_dir)
}

#[tauri::command]
pub fn play_take(
    engine: State<'_, SharedEngine>,
    file_path: String,
    offset_secs: Option<f64>,
    solo_track: Option<usize>,
) -> Result<PlaybackStatusDto, String> {
    lock_engine(&engine)?.play_take(&file_path, offset_secs.unwrap_or(0.0), solo_track)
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
    crate::take_ops_bridge::set_track_name_state(&mut guard.state, index, name)
}

#[tauri::command]
pub fn set_track_input_source(
    engine: State<'_, SharedEngine>,
    index: usize,
    input_source: i64,
) -> Result<(), String> {
    let route = crate::input_route::from_wire(input_source);
    let mut guard = lock_engine(&engine)?;
    crate::take_ops_bridge::set_track_input_state(&mut guard.state, index, route)?;
    // Keep the live HW OUT bus mixer routing in lock-step with the track patch so
    // MIX / IFB / HP feeds follow the crosspoint matrix (unpatched = silent).
    if let Ok(mut mixer) = guard.audio_out.mixer.lock() {
        mixer.set_track_input_source(index, route);
    }
    Ok(())
}

#[tauri::command]
pub fn retag_take_metadata(
    engine: State<'_, SharedEngine>,
    req: crate::take_ops_bridge::RetagTakeReq,
) -> Result<String, String> {
    let mut guard = lock_engine(&engine)?;
    crate::take_ops_bridge::retag_take_on_disk(&mut guard.state, req)
}

#[tauri::command]
pub fn trash_take(engine: State<'_, SharedEngine>, take_id: String) -> Result<String, String> {
    let mut guard = lock_engine(&engine)?;
    crate::take_ops_bridge::trash_take_on_disk(&mut guard.state, &take_id)
}

#[tauri::command]
pub async fn pick_folder(title: Option<String>) -> Result<Option<String>, String> {
    let heading = title.unwrap_or_else(|| "Select Folder".to_owned());
    tauri::async_runtime::spawn_blocking(move || crate::take_ops_bridge::pick_folder_native(&heading))
        .await
        .map_err(|e| format!("folder picker join error: {e}"))?
}

#[tauri::command]
pub fn set_pre_roll_secs(engine: State<'_, SharedEngine>, secs: u8) -> Result<u8, String> {
    let mut guard = lock_engine(&engine)?;
    let clamped = secs.min(15);
    guard.state.pre_roll_secs = clamped;
    Ok(clamped)
}

#[tauri::command]
pub fn get_always_record_config(
    engine: State<'_, SharedEngine>,
) -> Result<crate::always_record_bridge::AlwaysRecordConfigDto, String> {
    Ok(lock_engine(&engine)?.always_record.config.clone())
}

#[tauri::command]
pub fn set_always_record_config(
    engine: State<'_, SharedEngine>,
    config: crate::always_record_bridge::AlwaysRecordConfigDto,
) -> Result<crate::always_record_bridge::AlwaysRecordStatusDto, String> {
    let mut guard = lock_engine(&engine)?;
    let src_ch = guard.audio.active_channels.max(2);
    let sr = guard.audio.active_sample_rate.max(48_000);
    let state_snap = guard.state.clone();
    let sink = guard
        .always_record
        .configure_and_start(config, &state_snap, src_ch, sr)?;
    guard.audio.set_always_rec_sink(sink);
    Ok(guard.always_record.status())
}

#[tauri::command]
pub fn get_always_record_status(
    engine: State<'_, SharedEngine>,
) -> Result<crate::always_record_bridge::AlwaysRecordStatusDto, String> {
    Ok(lock_engine(&engine)?.always_record.status())
}

#[tauri::command]
pub fn rescue_missed_take(
    engine: State<'_, SharedEngine>,
    duration_secs: Option<u32>,
) -> Result<crate::types::TakeDto, String> {
    let mut guard = lock_engine(&engine)?;
    let want = duration_secs.unwrap_or(180).clamp(10, 600);
    let (ram_buf, ram_ch, ram_sr) = guard.audio.live_dsp.snapshot_last_secs(want.min(60));
    let pdir = std::path::PathBuf::from(guard.recorder.storage_paths().primary_dir);
    let target_dir = guard.always_record.config.target_dir.clone();
    let take = crate::always_record_bridge::rescue_missed_take_to_roll(
        &target_dir,
        &ram_buf,
        ram_ch,
        ram_sr,
        want,
        &guard.state,
        &pdir,
    )?;
    crate::persistence_bridge::persist_take_and_manifest(&take, &guard.state, &pdir);
    guard.state.takes.insert(0, take.clone());
    Ok(take)
}

#[tauri::command]
pub fn rescue_missed_take_by_tc(
    engine: State<'_, SharedEngine>,
    tc_in: String,
    tc_out: String,
) -> Result<crate::types::TakeDto, String> {
    let mut guard = lock_engine(&engine)?;
    let pdir = std::path::PathBuf::from(guard.recorder.storage_paths().primary_dir);
    let target_dir = guard.always_record.config.target_dir.clone();
    let take = crate::always_record_rescue::rescue_timecode_range_to_roll(
        &target_dir,
        &tc_in,
        &tc_out,
        &guard.state,
        &pdir,
    )?;
    crate::persistence_bridge::persist_take_and_manifest(&take, &guard.state, &pdir);
    guard.state.takes.insert(0, take.clone());
    Ok(take)
}

#[tauri::command]
pub fn set_track_dsp(
    engine: State<'_, SharedEngine>,
    patch: crate::live_monitor_dsp::TrackDspPatchDto,
) -> Result<(), String> {
    let mut guard = lock_engine(&engine)?;
    let mut state_clone = guard.state.clone();
    guard.monitor_dsp.apply_track_patch(&mut state_clone, patch)?;
    guard.state = state_clone;
    Ok(())
}

#[tauri::command]
pub fn set_monitor_state(
    engine: State<'_, SharedEngine>,
    patch: crate::live_monitor_dsp::MonitorPatchDto,
) -> Result<(), String> {
    let mut guard = lock_engine(&engine)?;
    let mut state_clone = guard.state.clone();
    guard.monitor_dsp.apply_monitor_patch(&mut state_clone, patch);
    guard.state = state_clone;
    Ok(())
}
