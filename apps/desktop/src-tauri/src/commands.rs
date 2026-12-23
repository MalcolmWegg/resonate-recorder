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

/// Start SHA-256 / mirror verification for a take that was just finished.
fn spawn_verify_if_new(
    engine: &State<'_, SharedEngine>,
    guard: &DesktopEngine,
    newest_before: Option<String>,
) {
    let newest = guard.state.takes.first().map(|t| t.id.clone());
    if let Some(id) = newest.filter(|id| Some(id) != newest_before.as_ref()) {
        crate::take_verify::spawn_take_verification(Arc::clone(&engine.0), id);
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
pub fn stop_record(
    app: tauri::AppHandle,
    engine: State<'_, SharedEngine>,
) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    let before = guard.state.takes.first().map(|t| t.id.clone());
    guard.stop_record()?;
    spawn_verify_if_new(&engine, &guard, before);
    if let Some(latest) = guard.state.takes.first() {
        if let Some(ref fp) = latest.file_path {
            crate::transcribe_queue::enqueue(
                crate::transcribe_queue::TranscribeJob {
                    wav: std::path::PathBuf::from(fp),
                    take_id: latest.id.clone(),
                    roll: latest.roll.clone(),
                    scene: latest.scene.clone(),
                    take: latest.take,
                    tc_start: latest.tc_start.clone(),
                },
                std::sync::Arc::clone(&engine.0),
                app,
            );
        }
    }
    Ok(guard.state.clone())
}

#[tauri::command]
pub fn mark_false_take(engine: State<'_, SharedEngine>) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    let before = guard.state.takes.first().map(|t| t.id.clone());
    guard.mark_false_take()?;
    spawn_verify_if_new(&engine, &guard, before);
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

/// Push the UI's per-track Arm and Solo flags (index-aligned) in one call.
#[tauri::command]
pub fn sync_tracks(
    engine: State<'_, SharedEngine>,
    armed: Vec<bool>,
    solo: Vec<bool>,
) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    guard.sync_tracks(&armed, &solo)?;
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
    let (state, paths, live) = {
        let guard = lock_engine(&engine)?;
        let sp = guard.get_storage_paths();
        let mut paths = vec![std::path::PathBuf::from(sp.primary_dir)];
        paths.extend(sp.backup_dir.map(std::path::PathBuf::from));
        let live = crate::report_bridge::LiveAudioFacts {
            buffer_frames: guard.audio.buffer_frames(),
            jitter_p99_us: guard.audio.live_active.then_some(guard.state.dpc_p99_us),
        };
        (guard.state.clone(), paths, live)
    };
    // Disk benchmark + probes run without holding the engine lock.
    Ok(run_cart_preflight(&state, paths, live))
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

/// Open `input_id` at `sample_rate` WITHOUT holding the engine lock during the (up to 3 s)
/// device open, so meters/timecode keep running. Refused while recording.
pub(crate) async fn reopen_audio_device(
    shared: Arc<Mutex<DesktopEngine>>,
    input_id: String,
    output_id: String,
    sample_rate: Option<u32>,
) -> Result<crate::audio_io::AudioDeviceListDto, String> {
    let req = {
        let mut guard = shared
            .lock()
            .map_err(|_| "engine state lock poisoned".to_owned())?;
        if guard.is_recording() {
            return Err("Live-Roll Lock: cannot change the audio interface while recording".into());
        }
        if guard.audio.opening {
            return Err("An audio interface is already being opened".into());
        }
        let sr = sample_rate.unwrap_or(guard.state.sample_rate);
        guard.audio.prepare_open(&input_id, &output_id, sr)
    };
    let opened = match req {
        Some(req) => Some(
            tauri::async_runtime::spawn_blocking(move || crate::audio_io::open_capture(req))
                .await
                .map_err(|e| format!("audio open join error: {e}"))?,
        ),
        None => None,
    };
    let (a_in, a_out, live, msg, result) = {
        let mut guard = shared
            .lock()
            .map_err(|_| "engine state lock poisoned".to_owned())?;
        let result = match opened {
            Some(res) => guard.audio.install(res),
            None => Ok(()),
        };
        reconfigure_always_record(&mut guard);
        guard.refresh_drives();
        let (a, b, c, d) = guard.audio.device_status_tuple();
        (a, b, c, d, result)
    };
    result?;
    if let Ok(mut g) = shared.lock() {
        g.clear_banner(crate::engine_bridge::BANNER_AUDIO_OPEN);
    }
    if live {
        wait_for_first_audio(Arc::clone(&shared)).await;
    }
    tauri::async_runtime::spawn_blocking(move || {
        crate::audio_io::enumerate_cpal_devices(a_in, a_out, live, msg)
    })
    .await
    .map_err(|e| format!("audio device scan failed: {e}"))
}

/// Drivers (PulseAudio/PipeWire especially) can take a second or two to deliver the first
/// buffer after a stream opens. Wait for real audio so a roll started right after selecting
/// an interface or changing the format does not lose its head. Never blocks the engine lock.
async fn wait_for_first_audio(shared: Arc<Mutex<DesktopEngine>>) {
    let flowing = tauri::async_runtime::spawn_blocking(move || {
        for _ in 0..150 {
            let n = shared
                .lock()
                .map(|g| g.audio.frames_captured())
                .unwrap_or(0);
            if n > 0 {
                return (true, shared);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        (false, shared)
    })
    .await;
    if let Ok((false, shared)) = flowing {
        if let Ok(mut g) = shared.lock() {
            g.push_banner(
                "WARNING",
                crate::engine_bridge::BANNER_AUDIO_OPEN,
                "Audio interface opened but no audio has arrived after 3 s — check the device",
            );
        }
    }
}

/// (absolute capture frame, TimeReference) used to timestamp Always-Record segments.
fn always_record_anchor(guard: &mut DesktopEngine) -> (u64, u64) {
    let abs = guard.audio.live_dsp.abs_frames();
    (abs, guard.capture_time_reference(abs))
}

/// Re-arm Always-Record for the current stream layout (channel count / rate may have changed).
pub(crate) fn reconfigure_always_record(guard: &mut DesktopEngine) {
    guard.audio.set_always_rec_sink(None);
    if !guard.always_record.config.enabled || !guard.audio.live_active {
        return;
    }
    let cfg = guard.always_record.config.clone();
    let state_snap = guard.state.clone();
    let (ch, sr) = (guard.audio.active_channels, guard.audio.active_sample_rate);
    let anchor = always_record_anchor(guard);
    match guard
        .always_record
        .configure_and_start(cfg, &state_snap, ch, sr, anchor)
    {
        Ok(sink) => guard.audio.set_always_rec_sink(sink),
        Err(e) => guard.push_banner(
            "WARNING",
            "ALWAYS_RECORD",
            &format!("Always-Record stopped: {e}"),
        ),
    }
}

#[tauri::command]
pub async fn select_audio_device(
    engine: State<'_, SharedEngine>,
    input_id: String,
    output_id: String,
) -> Result<crate::audio_io::AudioDeviceListDto, String> {
    let res = reopen_audio_device(
        Arc::clone(&engine.0),
        input_id.clone(),
        output_id.clone(),
        None,
    )
    .await?;
    // Remember the operator's choice so the cart comes back up on the same interface.
    let keep =
        |id: &str| (!id.is_empty() && id != crate::audio_io::NONE_DEVICE_ID).then(|| id.to_owned());
    crate::app_settings::update(|s| {
        s.audio_input_id = keep(&input_id);
        s.audio_output_id = keep(&output_id);
    })?;
    Ok(res)
}

#[tauri::command]
pub async fn set_audio_format(
    engine: State<'_, SharedEngine>,
    sample_rate: u32,
    bit_depth: u16,
    fps: String,
) -> Result<FullStateDto, String> {
    let shared = Arc::clone(&engine.0);
    let reopen = {
        let mut guard = shared
            .lock()
            .map_err(|_| "engine state lock poisoned".to_owned())?;
        guard.set_audio_format(sample_rate, bit_depth, &fps)?;
        (guard.audio.live_active && guard.audio.active_sample_rate != sample_rate).then(|| {
            (
                guard.audio.active_input_id.clone(),
                guard.audio.active_output_id.clone(),
            )
        })
    };
    if let Some((input, output)) = reopen {
        reopen_audio_device(Arc::clone(&shared), input, output, Some(sample_rate)).await?;
    }
    let guard = shared
        .lock()
        .map_err(|_| "engine state lock poisoned".to_owned())?;
    Ok(guard.state.clone())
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
    let mut guard = lock_engine(&engine)?;
    let paths = guard.set_storage_paths(primary_dir, backup_dir)?;
    if let Some(id) = guard.recovered_take.take() {
        crate::take_verify::spawn_take_verification(Arc::clone(&engine.0), id);
    }
    // Come back to the same drives after a restart.
    crate::app_settings::update(|s| {
        s.primary_dir = Some(paths.primary_dir.clone());
        s.backup_dir = paths.backup_dir.clone();
    })?;
    Ok(paths)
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
    if guard.is_recording() && guard.state.tracks.get(index).is_some_and(|t| t.armed) {
        return Err("Live-Roll Lock: cannot re-patch an armed track while recording".into());
    }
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
    let take_id = req.take_id.clone();
    let msg = crate::take_ops_bridge::retag_take_on_disk(&mut guard.state, req)?;
    // Persist the edit so the take list and reports match the file after a restart.
    let pdir = std::path::PathBuf::from(guard.recorder_primary_dir());
    if let Some(t) = guard.state.takes.iter().find(|t| t.id == take_id) {
        crate::persistence_bridge::persist_take_and_manifest(t, &guard.state, &pdir);
    }
    // The file bytes changed: re-verify against the mirror.
    drop(guard);
    crate::take_verify::spawn_take_verification(Arc::clone(&engine.0), take_id);
    Ok(msg)
}

#[tauri::command]
pub fn trash_take(engine: State<'_, SharedEngine>, take_id: String) -> Result<String, String> {
    let mut guard = lock_engine(&engine)?;
    let msg = crate::take_ops_bridge::trash_take_on_disk(&mut guard.state, &take_id)?;
    let pdir = std::path::PathBuf::from(guard.recorder_primary_dir());
    crate::persistence_bridge::forget_take(&take_id, &pdir)?;
    Ok(msg)
}

#[tauri::command]
pub async fn pick_folder(title: Option<String>) -> Result<Option<String>, String> {
    let heading = title.unwrap_or_else(|| "Select Folder".to_owned());
    tauri::async_runtime::spawn_blocking(move || {
        crate::take_ops_bridge::pick_folder_native(&heading)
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
    let (src_ch, sr) = if guard.audio.live_active {
        (
            guard.audio.active_channels.max(1),
            guard.audio.active_sample_rate,
        )
    } else {
        (2, guard.state.sample_rate)
    };
    let state_snap = guard.state.clone();
    let anchor = always_record_anchor(&mut guard);
    let sink = guard
        .always_record
        .configure_and_start(config, &state_snap, src_ch, sr, anchor)?;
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
    let (ram_buf, ram_ch, ram_sr, ram_end_abs) = if guard.audio.live_active {
        guard.audio.live_dsp.snapshot_tail(want.min(60))
    } else {
        (Vec::new(), 2, guard.state.sample_rate, 0)
    };
    let ram = crate::always_record_rescue::RamTail {
        samples: &ram_buf,
        channels: ram_ch,
        sample_rate: ram_sr,
        end_time_reference: guard.capture_time_reference(ram_end_abs),
    };
    let pdir = std::path::PathBuf::from(guard.recorder.storage_paths().primary_dir);
    let target_dir = if guard.always_record.config.enabled {
        guard.always_record.config.target_dir.clone()
    } else {
        String::new()
    };
    let take = crate::always_record_rescue::rescue_last_secs_to_roll(
        &target_dir,
        want,
        ram,
        &guard.state,
        &pdir,
    )?;
    // The rescued take used this take number: advance so the next roll does not reuse it.
    guard.state.take = guard.state.take.saturating_add(1);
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
    guard.state.take = guard.state.take.saturating_add(1);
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
    guard
        .monitor_dsp
        .apply_track_patch(&mut state_clone, patch)?;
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
    guard
        .monitor_dsp
        .apply_monitor_patch(&mut state_clone, patch);
    guard.state = state_clone;
    Ok(())
}
