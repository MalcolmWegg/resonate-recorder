//! Resonate Recorder Tauri v2 desktop backend library.

pub mod app_core;
mod audio;
mod cart;
mod drives;
mod playback;
mod remote;
mod script;
mod system;
mod takes;
mod timecode;

use std::sync::Arc;

use tauri::Manager;

#[cfg(all(windows, feature = "asio"))]
use audio::audio_io;
use audio::driver_watch;
use cart::commands;
use system::error_log;
use system::keep_awake;
use system::screen;
use system::show_commands;
use system::single_instance;
use system::stay_alive;
use system::two_programs;
use system::waveform_popout_bridge;
use system::web_guard;
use system::window_data;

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
