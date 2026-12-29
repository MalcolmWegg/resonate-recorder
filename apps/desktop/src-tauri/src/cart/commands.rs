//! Tauri v2 command handlers bridging React IPC calls to `DesktopEngine`.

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

#[tauri::command]
pub async fn list_audio_devices(
    engine: State<'_, SharedEngine>,
) -> Result<crate::audio::audio_io::AudioDeviceListDto, String> {
    let now = lock_engine(&engine)?.audio.device_status_tuple();
    scan_devices(now).await
}

/// The devices of this computer, with what is in use `now` (input, output, live, message).
async fn scan_devices(
    now: (String, String, bool, String),
) -> Result<crate::audio::audio_io::AudioDeviceListDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::audio::audio_io::enumerate_cpal_devices(now.0, now.1, now.2, now.3)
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
) -> Result<crate::audio::audio_io::AudioDeviceListDto, String> {
    let plan = {
        let mut guard = crate::system::stay_alive::lock(&shared);
        if guard.is_recording() {
            return Err("Live-Roll Lock: cannot change the audio interface while recording".into());
        }
        if guard.audio.opening {
            return Err("An audio interface is already being opened".into());
        }
        if sample_rate.is_none() && guard.audio.has_working_input(&input_id) {
            guard.audio.active_output_id = output_id;
            Err(guard.audio.device_status_tuple())
        } else {
            let sr = sample_rate.unwrap_or(guard.state.sample_rate);
            // The tape is laid out for this input. It gets nothing of the next one before it is
            // started for that.
            guard.audio.set_always_rec_sink(None);
            Ok(guard.audio.prepare_open(&input_id, &output_id, sr))
        }
    };
    let req = match plan {
        Ok(req) => req,
        Err(unchanged) => return scan_devices(unchanged).await,
    };
    let opened = match req {
        Some(req) => Some(
            tauri::async_runtime::spawn_blocking(move || crate::audio::audio_io::open_capture(req))
                .await
                .map_err(|e| format!("audio open join error: {e}"))?,
        ),
        None => None,
    };
    let (now, result) = {
        let mut guard = crate::system::stay_alive::lock(&shared);
        let result = match opened {
            Some(res) => guard.audio.install(res),
            None => Ok(()),
        };
        reconfigure_always_record(&mut guard);
        guard.refresh_drives();
        (guard.audio.device_status_tuple(), result)
    };
    result?;
    if let Ok(mut g) = shared.lock() {
        g.clear_banner(crate::cart::engine_bridge::BANNER_AUDIO_OPEN);
    }
    if now.2 {
        wait_for_first_audio(Arc::clone(&shared)).await;
    }
    scan_devices(now).await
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
                crate::cart::engine_bridge::BANNER_AUDIO_OPEN,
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
    // A failure is kept as the tape's fault and shown as a banner (`update_health_banners`).
    if let Ok(sink) = guard
        .always_record
        .configure_and_start(cfg, &state_snap, ch, sr, anchor)
    {
        guard.audio.set_always_rec_sink(sink);
    }
}

#[tauri::command]
pub async fn select_audio_device(
    engine: State<'_, SharedEngine>,
    input_id: String,
    output_id: String,
) -> Result<crate::audio::audio_io::AudioDeviceListDto, String> {
    let res = reopen_audio_device(
        Arc::clone(&engine.0),
        input_id.clone(),
        output_id.clone(),
        None,
    )
    .await?;
    // Remember the operator's choice so the cart comes back up on the same interface.
    let keep = |id: &str| {
        (!id.is_empty() && id != crate::audio::audio_io::NONE_DEVICE_ID).then(|| id.to_owned())
    };
    crate::system::app_settings::update(|s| {
        s.audio_input_id = keep(&input_id);
        s.audio_output_id = keep(&output_id);
    })?;
    Ok(res)
}

/// The key for a driver that sounds broken. It works in a take: that costs a short hole, which is
/// filled with silence and reported.
#[tauri::command]
pub async fn restart_audio_driver(engine: State<'_, SharedEngine>) -> Result<(), String> {
    let restart = lock_engine(&engine)?.audio.restart_input()?;
    tauri::async_runtime::spawn_blocking(restart)
        .await
        .map_err(|e| format!("the driver could not be started again: {e}"))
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
        let mut guard = crate::system::stay_alive::lock(&shared);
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
    let guard = crate::system::stay_alive::lock(&shared);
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

#[tauri::command]
pub fn get_always_record_config(
    engine: State<'_, SharedEngine>,
) -> Result<crate::takes::always_record_bridge::AlwaysRecordConfigDto, String> {
    Ok(lock_engine(&engine)?.always_record.config.clone())
}

#[tauri::command]
pub fn set_always_record_config(
    engine: State<'_, SharedEngine>,
    config: crate::takes::always_record_bridge::AlwaysRecordConfigDto,
) -> Result<crate::takes::always_record_bridge::AlwaysRecordStatusDto, String> {
    if config.enabled && !config.target_dir.trim().is_empty() {
        // Said at once if it cannot be, and before the engine is locked.
        std::fs::create_dir_all(crate::takes::always_record_bridge::tape_folder(&config))
            .map_err(|e| format!("create _AlwaysRecord dir: {e}"))?;
    }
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
    let (status, cfg) = (
        guard.always_record.status(),
        guard.always_record.config.clone(),
    );
    drop(guard);
    // Running again after a restart, without anybody having to think of it.
    crate::system::app_settings::update(|s| s.always_record = Some(cfg))?;
    Ok(status.measured())
}

#[tauri::command(async)]
pub fn get_always_record_status(
    engine: State<'_, SharedEngine>,
) -> Result<crate::takes::always_record_bridge::AlwaysRecordStatusDto, String> {
    let status = lock_engine(&engine)?.always_record.status();
    Ok(status.measured())
}
