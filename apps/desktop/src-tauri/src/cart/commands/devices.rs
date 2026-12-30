//! Choosing and restarting the sound device.

use super::{lock_engine, reconfigure_always_record, SharedEngine};
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::FullStateDto;
use std::sync::{Arc, Mutex};
use tauri::State;

#[tauri::command]
pub async fn list_audio_devices(
    engine: State<'_, SharedEngine>,
) -> Result<crate::audio::audio_io::AudioDeviceListDto, String> {
    let (now, rolling) = {
        let g = lock_engine(&engine)?;
        (g.audio.device_status_tuple(), g.is_recording())
    };
    scan_devices(now, rolling).await
}

/// The devices of this computer, with what is in use `now` (input, output, live, message).
pub(super) async fn scan_devices(
    now: (String, String, bool, String),
    rolling: bool,
) -> Result<crate::audio::audio_io::AudioDeviceListDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::audio::audio_io::enumerate_cpal_devices(now, rolling)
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
        Err(unchanged) => return scan_devices(unchanged, false).await,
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
    scan_devices(now, false).await
}

/// Drivers (PulseAudio/PipeWire especially) can take a second or two to deliver the first
/// buffer after a stream opens. Wait for real audio so a roll started right after selecting
/// an interface or changing the format does not lose its head. Never blocks the engine lock.
pub(super) async fn wait_for_first_audio(shared: Arc<Mutex<DesktopEngine>>) {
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
