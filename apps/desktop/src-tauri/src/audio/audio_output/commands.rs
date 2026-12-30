//! The outputs as the screen asks for them.

use super::opening::Carry;
use super::turn_on;
use crate::audio::audio_io::{enumerate_devices, AudioDeviceDto};
use crate::audio::bus_matrix::{
    OutputBusOptionsPatchDto, OutputMatrixStateDto, TrackMixSendPatchDto,
};
use crate::cart::commands::SharedEngine;
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub async fn list_output_devices(
    engine: State<'_, SharedEngine>,
) -> Result<Vec<AudioDeviceDto>, String> {
    let rolling = crate::system::stay_alive::lock(&engine.0).is_recording();
    tauri::async_runtime::spawn_blocking(move || enumerate_devices(false, "out:", rolling))
        .await
        .map_err(|e| format!("list_output_devices join error: {e}"))
}

#[tauri::command]
pub fn get_output_matrix_state(
    engine: State<'_, SharedEngine>,
) -> Result<OutputMatrixStateDto, String> {
    let eng = crate::system::stay_alive::lock(&engine.0);
    Ok(eng.audio_out.snapshot())
}

#[tauri::command]
pub async fn set_hardware_output_enabled(
    engine: State<'_, SharedEngine>,
    enabled: bool,
    device_id: Option<String>,
) -> Result<OutputMatrixStateDto, String> {
    let eng = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || {
        let lock = || eng.lock().map_err(|_| "engine lock poisoned".to_owned());
        lock()?.clear_banner(crate::audio::output_resume::BANNER_LTC_OUT);
        if !enabled {
            return Ok(lock()?.audio_out.turn_off());
        }
        // The screen shows why it failed and reads the real state again.
        turn_on(&eng, device_id.as_deref(), Carry::Everything)
    })
    .await
    .map_err(|e| format!("set_hardware_output_enabled join error: {e}"))?
}

#[tauri::command]
pub fn set_bus_output_route(
    engine: State<'_, SharedEngine>,
    bus_index: usize,
    physical_channel: u16,
) -> Result<OutputMatrixStateDto, String> {
    let eng = crate::system::stay_alive::lock(&engine.0);
    if let Ok(mut g) = eng.audio_out.mixer.lock() {
        g.set_bus_route(bus_index, physical_channel);
    }
    Ok(eng.audio_out.snapshot())
}

#[tauri::command]
pub fn set_output_bus_options(
    engine: State<'_, SharedEngine>,
    patch: OutputBusOptionsPatchDto,
) -> Result<OutputMatrixStateDto, String> {
    let mut eng = crate::system::stay_alive::lock(&engine.0);
    if let Ok(mut g) = eng.audio_out.mixer.lock() {
        g.apply_options(&patch);
    }
    if let Some(on) = patch.slate_on_tracks {
        eng.audio.talkback.slate_on_all(on);
    }
    if patch.ltc_out_enabled == Some(false) {
        eng.stop_resumed_ltc();
    }
    Ok(eng.audio_out.snapshot())
}

#[tauri::command]
pub fn set_track_mix_send(
    engine: State<'_, SharedEngine>,
    patch: TrackMixSendPatchDto,
) -> Result<OutputMatrixStateDto, String> {
    let mut eng = crate::system::stay_alive::lock(&engine.0);
    eng.set_mix_send(&patch)?;
    Ok(eng.audio_out.snapshot())
}
