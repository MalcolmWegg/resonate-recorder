//! Resonate Recorder Tauri v2 desktop backend library.

pub mod always_record_bridge;
pub mod always_record_rescue;
pub mod audio_io;
pub mod audio_output;
pub mod bus_matrix;
pub mod bus_matrix_types;
pub mod commands;
pub mod control_playback_bridge;
pub mod engine_bridge;
pub mod input_route;
pub mod live_dsp_bridge;
pub mod live_monitor_dsp;
pub mod m7_bridge;
pub mod meter_engine;
pub mod persistence_bridge;
pub mod playback_bridge;
pub mod recorder_bridge;
pub mod recorder_meta;
pub mod report_bridge;
pub mod runtime_bridge;
pub mod seed;
pub mod take_ops_bridge;
pub mod tc_clock;
pub mod types;
pub mod waveform_popout_bridge;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{Emitter, Manager};

use crate::commands::SharedEngine;
use crate::engine_bridge::DesktopEngine;

/// Launch the Tauri v2 application wired to `DesktopEngine` and the 60fps meter emitter.
pub fn run() {
    let shared = Arc::new(Mutex::new(DesktopEngine::new()));
    let emitter_engine = Arc::clone(&shared);
    let companion_info = control_playback_bridge::spawn_lan_control_server(Arc::clone(&shared));

    let builder = tauri::Builder::default()
        .manage(SharedEngine(shared))
        .manage(control_playback_bridge::SharedCompanionInfo(companion_info))
        .setup(move |app| {
            let handle = app.handle().clone();
            let eng = Arc::clone(&emitter_engine);
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_millis(16));
                if let Ok(mut guard) = eng.lock() {
                    let frame = guard.tick_meters();
                    let _ = handle.emit("meter-frame", frame);
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<SharedEngine>();
                if let Ok(mut guard) = state.0.lock() {
                    if guard.check_ui_close().is_err() {
                        api.prevent_close();
                        let _ = window.emit("state-sync", guard.state.clone());
                    }
                };
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_full_state,
            commands::start_record,
            commands::stop_record,
            commands::mark_false_take,
            commands::step_scene,
            commands::set_slate,
            commands::sync_tracks,
            commands::set_track_arm,
            commands::set_track_solo,
            commands::set_track_name,
            commands::set_track_input_source,
            commands::retag_take_metadata,
            commands::trash_take,
            commands::pick_folder,
            commands::set_pre_roll_secs,
            commands::get_always_record_config,
            commands::set_always_record_config,
            commands::get_always_record_status,
            commands::rescue_missed_take,
            commands::rescue_missed_take_by_tc,
            commands::set_track_dsp,
            commands::set_monitor_state,
            audio_output::list_output_devices,
            audio_output::get_output_matrix_state,
            audio_output::set_hardware_output_enabled,
            audio_output::set_bus_output_route,
            audio_output::set_output_bus_options,
            audio_output::set_track_mix_send,
            waveform_popout_bridge::read_take_waveform,
            waveform_popout_bridge::open_popout_window,
            control_playback_bridge::get_companion_info,
            control_playback_bridge::detect_wav_bpm,
            control_playback_bridge::save_live_time_machine,
            commands::clear_all_clips,
            commands::toggle_tone,
            commands::request_ui_close,
            commands::export_report,
            commands::run_preflight_audit,
            commands::list_audio_devices,
            commands::select_audio_device,
            commands::set_audio_format,
            commands::set_meter_ballistics,
            commands::get_storage_paths,
            commands::set_storage_paths,
            commands::play_take,
            commands::stop_playback,
            runtime_bridge::get_runtime_env,
            runtime_bridge::check_for_updates,
            runtime_bridge::get_whisper_models,
            runtime_bridge::install_whisper_model,
            runtime_bridge::delete_whisper_model,
            m7_bridge::import_sides_document,
            m7_bridge::import_sides_pdf_bytes,
            m7_bridge::import_callsheet_csv,
            m7_bridge::export_take_transcript_srt,
            m7_bridge::save_time_machine_rehearsal,
        ]);

    if let Err(err) = builder.run(tauri::generate_context!()) {
        eprintln!("resonate-desktop runtime error: {err}");
    }
}
