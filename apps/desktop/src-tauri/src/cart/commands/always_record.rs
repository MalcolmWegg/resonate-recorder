//! The Always-Record tape as the screen asks for it.

use super::{lock_engine, SharedEngine};
use crate::cart::engine_bridge::DesktopEngine;
use tauri::State;

/// (absolute capture frame, TimeReference) used to timestamp Always-Record segments.
pub(super) fn always_record_anchor(guard: &mut DesktopEngine) -> (u64, u64) {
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
