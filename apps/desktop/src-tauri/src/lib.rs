//! Resonate Recorder Tauri v2 desktop backend library.

pub mod always_record_bridge;
pub mod always_record_rescue;
pub mod app_settings;
pub mod audio_io;
pub mod audio_output;
mod auto_roll;
pub mod block_clock;
pub mod bus_matrix;
pub mod bus_matrix_types;
pub mod cart_setup;
pub mod commands;
pub mod companion_bridge;
mod companion_sides;
pub mod control_playback_bridge;
pub mod drive_space;
pub mod drive_writer;
pub mod driver_watch;
pub mod engine_bridge;
pub mod input_route;
pub mod keep_awake;
pub mod live_bridge;
pub mod live_dsp_bridge;
pub mod live_follow;
pub mod ltc_out;
pub mod m7_bridge;
pub mod meter_engine;
pub mod monitor_bus;
pub mod monitor_commands;
pub mod output_resume;
pub mod persistence_bridge;
pub mod playback_bridge;
mod power_watch;
pub mod recorder_bridge;
pub mod recorder_meta;
pub mod report_bridge;
pub mod rescue_commands;
mod roll_delivery;
mod runtime_bridge;
pub mod seed;
pub mod sides_session;
pub mod single_instance;
pub mod take_journal;
pub mod take_ops_bridge;
pub mod take_speech;
mod take_verify;
pub mod talk_commands;
pub mod talkback;
pub mod tc_clock;
pub mod tc_commands;
pub mod tc_engine;
pub mod tc_settings;
pub mod tod_run;
pub mod transcribe_queue;
pub mod types;
pub mod update_install;
pub mod waveform_popout_bridge;
mod web_guard;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{Emitter, Manager};

use crate::commands::SharedEngine;
use crate::engine_bridge::DesktopEngine;

/// Started only for a small job (measure drivers, try out or run an ASIO driver)? Then this does it.
pub fn did_a_side_job() -> bool {
    driver_watch::was_asked() || served_a_driver()
}

#[cfg(all(windows, feature = "asio"))]
fn served_a_driver() -> bool {
    let mut args = std::env::args().skip(1);
    let (job, what) = (args.next(), args.next().unwrap_or_default());
    match job.as_deref() {
        Some(audio_io::asio::FLAG) => println!("{}", audio_io::asio::on_trial(&what)),
        Some(audio_io::asio::HOST_FLAG) => audio_io::asio_host::run(&what),
        _ => return false,
    }
    true
}
#[cfg(not(all(windows, feature = "asio")))]
fn served_a_driver() -> bool {
    false
}

/// Launch the Tauri v2 application wired to `DesktopEngine` and the 60fps meter emitter.
pub fn run() {
    let paths = rr_storage::resolve_current_exe_paths(None, false);
    let config_dir = paths.config_dir.clone();
    let Some(only_copy) = single_instance::claim(&config_dir) else {
        return;
    };
    runtime_bridge::keep_window_data_with_app(&paths);
    // For as long as the program is open, recording or not.
    let _awake = keep_awake::KeepAwake::start();
    let power_note = config_dir.join("power-mode-before.txt");
    let speed = rr_diagnostics::full_speed(&power_note);
    if cfg!(windows) {
        eprintln!("resonate-desktop: {speed:?}");
    }
    let settings_problem = app_settings::problem();
    let settings = app_settings::load();
    let shared = Arc::new(Mutex::new(DesktopEngine::with_folders(
        settings.primary_dir.as_deref(),
        settings.backup_dir.as_deref(),
    )));
    let emitter_engine = Arc::clone(&shared);
    let restore_engine = Arc::clone(&shared);
    if let Ok(mut g) = shared.lock() {
        if let Some(problem) = settings_problem {
            g.push_banner("CRITICAL", "SETTINGS", problem);
        }
        if let Some(cart) = &settings.cart {
            g.restore_cart(cart);
        }
        g.restore_tc(settings.tc.clone());
        // Starts as soon as the interface is open (`reconfigure_always_record`).
        if let Some(tape) = &settings.always_record {
            g.always_record.config = tape.clone();
        }
        for id in std::mem::take(&mut g.recovered_takes) {
            take_verify::spawn_take_verification(Arc::clone(&shared), id);
        }
    }
    let companion = Arc::new(Mutex::new(companion_bridge::CompanionRuntime::default()));
    // LAN Companion binds every interface, so it only starts if the operator turned it on.
    if settings.companion_enabled {
        if let Err(e) = companion_bridge::start_companion(Arc::clone(&shared), &companion) {
            if let Ok(mut g) = shared.lock() {
                g.push_banner("WARNING", "COMPANION", &e);
            }
        }
    }

    let builder = web_guard::guard(tauri::Builder::default())
        .manage(SharedEngine(shared))
        .manage(live_follow::LiveFollowState::default())
        .manage(companion_bridge::SharedCompanionInfo(companion))
        .setup(move |app| {
            companion_sides::install_app_handle(app.handle().clone());
            // Re-open the interface the operator last used, so a restarted cart is live again.
            if let Some(input) = settings.audio_input_id.clone() {
                let output = settings
                    .audio_output_id
                    .clone()
                    .unwrap_or_else(|| audio_io::NONE_DEVICE_ID.to_owned());
                tauri::async_runtime::spawn(cart_setup::reopen_last_interface(
                    Arc::clone(&restore_engine),
                    input,
                    output,
                ));
            }
            output_resume::resume_ltc(
                Arc::clone(&restore_engine),
                settings.audio_input_id.is_some(),
            );
            cart_setup::keep_saved(Arc::clone(&restore_engine), settings.cart.clone());
            drive_space::watch(Arc::clone(&restore_engine));
            power_watch::watch(Arc::clone(&restore_engine));
            roll_delivery::watch(Arc::clone(&restore_engine));
            let front = app.handle().clone();
            let sound = Arc::clone(&emitter_engine);
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(1));
                audio_io::comeback::follow_new_names(&sound);
                if only_copy.asked_to_show() {
                    if let Some(w) = front.get_webview_window("main") {
                        let _ = w.unminimize();
                        let _ = w.set_focus();
                    }
                }
            });
            let handle = app.handle().clone();
            let eng = Arc::clone(&emitter_engine);
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_millis(16));
                if let Ok(mut guard) = eng.lock() {
                    let before = guard.state.takes.first().map(|t| t.id.clone());
                    if guard.follow_camera() {
                        commands::after_stop(&handle, &eng, &guard, before);
                    }
                    let frame = guard.tick_meters();
                    let behind =
                        guard.audio.live_active && guard.always_record.is_behind(&guard.state);
                    if guard.take_tc_moved() || behind {
                        // Always-Record stamps its files from the clock it was armed with, and
                        // records the tracks and inputs it was armed with.
                        commands::reconfigure_always_record(&mut guard);
                    }
                    let _ = handle.emit("meter-frame", frame);
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                // A pop-out may close at any time. Only the main window ends the program.
                if window.label() != "main" {
                    return;
                }
                let mut stay = false;
                let state = window.state::<SharedEngine>();
                if let Ok(mut guard) = state.0.lock() {
                    if guard.check_ui_close().is_err() {
                        stay = true;
                        api.prevent_close();
                        let _ = window.emit("state-sync", guard.state.clone());
                    }
                };
                if !stay {
                    for (label, pop_out) in window.app_handle().webview_windows() {
                        if label != "main" {
                            let _ = pop_out.destroy();
                        }
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_full_state,
            commands::start_record,
            commands::stop_record,
            live_follow::live_follow_status,
            live_follow::install_live_follow,
            live_follow::remove_live_follow,
            live_follow::start_live_follow,
            live_follow::stop_live_follow,
            live_follow::live_follow_new_take,
            commands::mark_false_take,
            commands::step_scene,
            commands::set_slate,
            commands::set_project,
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
            rescue_commands::rescue_missed_take,
            rescue_commands::rescue_missed_take_by_tc,
            monitor_commands::set_track_dsp,
            monitor_commands::set_monitor_state,
            audio_output::list_output_devices,
            audio_output::get_output_matrix_state,
            audio_output::set_hardware_output_enabled,
            audio_output::set_bus_output_route,
            audio_output::set_output_bus_options,
            audio_output::set_track_mix_send,
            talk_commands::set_talk,
            talk_commands::set_talkback_input,
            waveform_popout_bridge::read_take_waveform,
            waveform_popout_bridge::open_popout_window,
            companion_bridge::get_companion_info,
            companion_bridge::set_companion_enabled,
            companion_bridge::set_companion_view_without_pin,
            companion_sides::push_companion_sides,
            control_playback_bridge::detect_wav_bpm,
            control_playback_bridge::save_live_time_machine,
            commands::clear_all_clips,
            commands::toggle_tone,
            commands::request_ui_close,
            commands::export_report,
            roll_delivery::view::get_roll_delivery,
            roll_delivery::view::write_roll_lists,
            roll_delivery::eject::eject_drive,
            roll_delivery::pack::make_wrap_pack,
            roll_delivery::pack::cancel_wrap_pack,
            commands::run_preflight_audit,
            driver_watch::measure_drivers,
            driver_watch::stop_measuring_drivers,
            commands::list_audio_devices,
            commands::select_audio_device,
            commands::set_audio_format,
            tc_commands::set_tc_config,
            tc_commands::tc_action,
            auto_roll::set_auto_roll,
            commands::set_meter_ballistics,
            commands::get_storage_paths,
            commands::set_storage_paths,
            commands::play_take,
            commands::stop_playback,
            runtime_bridge::get_runtime_env,
            runtime_bridge::check_for_updates,
            runtime_bridge::open_release_page,
            update_install::install_update,
            runtime_bridge::get_whisper_models,
            runtime_bridge::install_whisper_model,
            runtime_bridge::delete_whisper_model,
            m7_bridge::import_sides_document,
            m7_bridge::import_sides_pdf_bytes,
            m7_bridge::import_callsheet_csv,
            m7_bridge::export_take_transcript_srt,
            transcribe_queue::load_take_transcripts,
            transcribe_queue::transcribe_take,
            transcribe_queue::speech_engine_ready,
            sides_session::save_sides_session,
            sides_session::load_sides_session,
            sides_session::save_sides_pdf,
            sides_session::load_sides_pdf,
            m7_bridge::save_time_machine_rehearsal,
        ]);

    match builder.build(tauri::generate_context!()) {
        Ok(app) => app.run(move |app, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = &event {
                if web_guard::is_building() {
                    api.prevent_exit();
                }
            }
            if let tauri::RunEvent::Exit = event {
                let engine = Arc::clone(&app.state::<SharedEngine>().0);
                persistence_bridge::save_later(move || cart_setup::save_now(&engine));
                persistence_bridge::finish_saving(Duration::from_secs(10));
                rr_diagnostics::normal_speed(&power_note);
            }
        }),
        Err(err) => eprintln!("resonate-desktop runtime error: {err}"),
    }
}
