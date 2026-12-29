//! Resonate Recorder Tauri v2 desktop backend library.

pub mod always_record_bridge;
pub mod always_record_rescue;
pub mod app_core;
pub mod app_settings;
pub mod audio_io;
pub mod audio_output;
mod auto_roll;
pub mod block_clock;
mod bridges;
pub mod bus_matrix;
pub mod bus_matrix_types;
mod cards;
pub mod cart_setup;
pub mod commands;
pub mod companion_bridge;
mod companion_sides;
mod console_log;
pub mod control_playback_bridge;
mod drive_identity;
pub mod drive_space;
pub mod drive_writer;
pub mod driver_watch;
pub mod engine_bridge;
mod error_log;
pub mod fast_thread;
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
mod mtc_in;
pub mod output_resume;
pub mod persistence_bridge;
mod play_mix;
pub mod play_out;
pub mod playback_bridge;
mod power_watch;
pub mod recorder_bridge;
pub mod recorder_meta;
pub mod report_bridge;
pub mod rescue_commands;
mod roll_again;
mod roll_delivery;
mod runtime_bridge;
mod safe_file;
pub mod screen;
pub mod seed;
mod show_commands;
mod show_settings;
pub mod sides_session;
pub mod single_instance;
mod snapshots;
pub mod songs;
mod stay_alive;
mod take_batch;
pub mod take_journal;
mod take_listen;
mod take_move;
pub mod take_ops_bridge;
pub mod take_parts;
pub mod take_speech;
mod take_verify;
pub mod talk_commands;
pub mod talkback;
pub mod tc_clock;
pub mod tc_commands;
mod tc_drift;
pub mod tc_engine;
pub mod tc_settings;
mod third_copy;
pub mod tod_run;
pub mod transcribe_queue;
mod two_programs;
pub mod types;
pub mod update_install;
pub mod waveform_popout_bridge;
mod web_guard;
mod window_data;

use std::sync::Arc;

use tauri::Manager;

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

/// The commands that belong to the windows.
const WINDOW_COMMANDS: [&str; 3] = ["open_popout_window", "pick_folder", "set_window_zoom"];

fn window_commands(invoke: tauri::ipc::Invoke) -> bool {
    let handler = stay_alive::guarded(tauri::generate_handler![
        waveform_popout_bridge::open_popout_window,
        waveform_popout_bridge::set_window_zoom,
        commands::pick_folder,
    ]);
    handler(invoke)
}

/// The windows as set up in `tauri.conf.json`. In STRICT NDA mode they keep nothing.
fn window_context() -> tauri::Context {
    let mut context = tauri::generate_context!();
    for window in &mut context.config_mut().app.windows {
        window.incognito = show_commands::windows_are_private();
    }
    context
}

/// Launch the app. A program that was started to be the window of a recorder is only that.
pub fn run() {
    let paths = rr_storage::resolve_current_exe_paths(None, false);
    let who = if two_programs::is_the_window() {
        "window"
    } else {
        "recorder"
    };
    error_log::install(&paths.config_dir, who);
    if two_programs::is_the_window() {
        window_data::place_window_data(&paths);
        return two_programs::window::run();
    }
    let Some(only_copy) = single_instance::claim(&paths.config_dir) else {
        return;
    };
    // For as long as the program is open, recording or not.
    let _awake = keep_awake::KeepAwake::start();
    let core = app_core::Core::new(&paths.config_dir);
    if two_programs::wanted() {
        return two_programs::recorder::run(core, only_copy);
    }
    window_data::place_window_data(&paths);
    start_as_one(core, only_copy);
}

fn start_as_one(core: app_core::Core, only_copy: single_instance::OnlyCopy) {
    let core = Arc::new(core);
    let begins = Arc::clone(&core);
    run_as_one(core, move |app| {
        screen::install(screen::Here(app.clone()));
        begins.begin(only_copy);
    });
}

/// Recorder and windows in one program. `ready` is called once the windows are there. Comes back
/// only if they cannot be opened.
fn run_as_one(core: Arc<app_core::Core>, ready: impl FnOnce(&tauri::AppHandle) + Send + 'static) {
    let (at_close, at_end) = (Arc::clone(&core), Arc::clone(&core));
    let others = app_core::commands();
    let back = Arc::clone(&core.engine);
    let builder = core
        .manage(web_guard::guard(tauri::Builder::default(), move || {
            web_guard::say_so(&back);
        }))
        .setup(move |app| {
            ready(app.handle());
            Ok(())
        })
        .on_window_event(move |window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                // A pop-out may close at any time. Only the main window ends the program.
                if window.label() != screen::MAIN {
                    return;
                }
                if at_close.may_close() {
                    screen::close_pop_outs(window.app_handle());
                } else {
                    api.prevent_close();
                }
            }
        })
        .invoke_handler(move |invoke| {
            if WINDOW_COMMANDS.contains(&invoke.message.command()) {
                window_commands(invoke)
            } else {
                others(invoke)
            }
        });

    match builder.build(window_context()) {
        Ok(app) => app.run(move |_, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = &event {
                if web_guard::is_building() {
                    api.prevent_exit();
                }
            }
            if let tauri::RunEvent::Exit = event {
                at_end.finish();
            }
        }),
        Err(err) => error_log::note_error("the app cannot run", err),
    }
}
