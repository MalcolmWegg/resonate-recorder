//! Everything of the app but its windows: the engine, and what watches over it.

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{Builder, Runtime};

use crate::app_settings::AppSettings;
use crate::bridges::{Bridges, SharedBridges};
use crate::commands::SharedEngine;
use crate::companion_bridge::{self, CompanionRuntime, SharedCompanionInfo};
use crate::engine_bridge::DesktopEngine;
use crate::single_instance::OnlyCopy;
use crate::stay_alive::{self, caught, keep_doing, lock, Rounds};
use crate::{
    app_settings, audio_io, cart_setup, commands, drive_space, error_log, live_follow,
    output_resume, persistence_bridge, power_watch, roll_delivery, screen, take_verify,
};

/// Time between two looks at the meters.
const FRAME: Duration = Duration::from_millis(16);

pub struct Core {
    pub engine: Arc<Mutex<DesktopEngine>>,
    companion: Arc<Mutex<CompanionRuntime>>,
    bridges: Bridges,
    settings: AppSettings,
    power_note: PathBuf,
}

impl Core {
    /// Bring back the cart as it was left, but nothing that needs a window or takes long.
    pub fn new(config_dir: &std::path::Path) -> Self {
        let power_note = config_dir.join("power-mode-before.txt");
        let speed = rr_diagnostics::full_speed(&power_note);
        if cfg!(windows) {
            error_log::note(&format!("{speed:?}"));
        }
        let settings_problem = app_settings::problem();
        let settings = app_settings::load();
        app_settings::mend();
        crate::show_commands::windows_are_private();
        let engine = Arc::new(Mutex::new(DesktopEngine::with_folders(
            settings.primary_dir.as_deref(),
            settings.backup_dir.as_deref(),
        )));
        if let Ok(mut g) = engine.lock() {
            if let Some(problem) = settings_problem {
                g.push_banner("CRITICAL", app_settings::BANNER, &problem);
            }
            if let Some(cart) = &settings.cart {
                g.restore_cart(cart);
            }
            g.restore_tc(settings.tc.clone());
            g.audio_out.play_to = settings.play_to.clone();
            g.listening.when = settings.take_check;
            g.third.place = settings.third.clone();
            // Starts as soon as the interface is open (`reconfigure_always_record`).
            if let Some(tape) = &settings.always_record {
                g.always_record.config = tape.clone();
            }
            for id in std::mem::take(&mut g.recovered_takes) {
                take_verify::spawn_take_verification(Arc::clone(&engine), id);
            }
        }
        let companion = Arc::new(Mutex::new(CompanionRuntime::default()));
        // LAN Companion binds every interface, so it only starts if the operator turned it on.
        if settings.companion_enabled {
            if let Err(e) = companion_bridge::start_companion(Arc::clone(&engine), &companion) {
                if let Ok(mut g) = engine.lock() {
                    g.push_banner("WARNING", "COMPANION", &e);
                }
            }
        }
        let bridges = Bridges::start(Arc::clone(&engine), settings.bridges.clone());
        Self {
            engine,
            companion,
            bridges,
            settings,
            power_note,
        }
    }

    /// What the commands work with.
    pub fn manage<R: Runtime>(&self, builder: Builder<R>) -> Builder<R> {
        builder
            .manage(SharedEngine(Arc::clone(&self.engine)))
            .manage(live_follow::LiveFollowState::default())
            .manage(SharedCompanionInfo(Arc::clone(&self.companion)))
            .manage(SharedBridges(self.bridges.clone()))
            .manage(crate::play_out::Sounds::default())
    }

    /// Start the sound and everything that watches, once `screen` is there to be told.
    pub fn begin(&self, only_copy: OnlyCopy) {
        let engine = || Arc::clone(&self.engine);
        // Re-open the interface the operator last used, so a restarted cart is live again.
        if let Some(input) = self.settings.audio_input_id.clone() {
            let output = self.settings.audio_output_id.clone();
            let output = output.unwrap_or_else(|| audio_io::NONE_DEVICE_ID.to_owned());
            tauri::async_runtime::spawn(cart_setup::reopen_last_interface(engine(), input, output));
        }
        output_resume::resume_ltc(engine(), self.settings.audio_input_id.is_some());
        cart_setup::keep_saved(engine(), self.settings.cart.clone());
        drive_space::watch(engine());
        power_watch::watch(engine());
        roll_delivery::watch(engine());
        crate::cards::watch(&self.engine);
        crate::third_copy::watch(&self.engine);
        crate::take_listen::watch(&self.engine);
        let sound = engine();
        keep_doing("new-names", sound, move |sound| {
            std::thread::sleep(Duration::from_secs(1));
            audio_io::comeback::follow_new_names(sound);
            if only_copy.asked_to_show() {
                screen::front();
            }
            ControlFlow::Continue(())
        });
        let mut meters = Meters::default();
        keep_doing("meters", engine(), move |engine| {
            std::thread::sleep(FRAME);
            meters.look(engine, tick);
            ControlFlow::Continue(())
        });
    }

    /// May the app close? If not, the screen shows why.
    pub fn may_close(&self) -> bool {
        let mut guard = lock(&self.engine);
        // If even the question fails, only a take is a reason to stay.
        let may = caught(|| guard.check_ui_close().is_ok());
        let may = may.unwrap_or_else(|| !guard.is_recording());
        if !may {
            screen::tell("state-sync", &guard.state);
        }
        may
    }

    /// The last thing before the program ends.
    pub fn finish(&self) {
        // A fault in one of these must not keep the others from being done.
        let _ = caught(|| self.bridges.end());
        let engine = Arc::clone(&self.engine);
        persistence_bridge::save_later(move || cart_setup::save_now(&engine));
        persistence_bridge::finish_saving(Duration::from_secs(10));
        // In STRICT NDA mode the last changes to the cart went to the end of the queue.
        persistence_bridge::finish_saving(Duration::from_secs(10));
        let _ = caught(|| rr_diagnostics::normal_speed(&self.power_note));
        error_log::finish(Duration::from_secs(1));
    }
}

/// The thread that looks at everything sixty times a second.
#[derive(Default)]
struct Meters {
    rounds: Rounds,
}

impl Meters {
    /// One look. If `tick` fails, the next one waits a little; meanwhile the keys work, and what
    /// failed elsewhere is still put right at once.
    fn look(
        &mut self,
        engine: &Arc<Mutex<DesktopEngine>>,
        tick: impl FnOnce(&Arc<Mutex<DesktopEngine>>),
    ) {
        stay_alive::look_after(engine);
        if !self.rounds.rest().is_zero() {
            return;
        }
        if self.rounds.run(engine, || tick(engine)).is_none() {
            // The screen learns from the ticks that there is something new. This one is missing.
            screen::tell("state-sync", &lock(engine).state);
        }
    }
}

fn tick(engine: &Arc<Mutex<DesktopEngine>>) {
    let mut guard = lock(engine);
    guard.audio_out.unlock_again();
    let before = guard.state.takes.first().map(|t| t.id.clone());
    if guard.follow_camera() {
        commands::after_stop(engine, &guard, before);
    }
    guard.roll_again_if_owed(Instant::now());
    screen::rolls(guard.who_rolls());
    let frame = guard.tick_meters();
    let behind = guard.audio.live_active && guard.always_record.is_behind(&guard.state);
    if guard.take_tc_moved() || behind {
        // Always-Record stamps its files from the clock it was armed with, and records
        // the tracks and inputs it was armed with.
        commands::reconfigure_always_record(&mut guard);
    }
    screen::tell("meter-frame", &frame);
}

/// Every command that needs no window (the others: `window_commands`).
pub fn commands<R: Runtime>() -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    stay_alive::guarded(all_commands())
}

fn all_commands<R: Runtime>() -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        crate::commands::get_full_state,
        crate::error_log::note_window_error,
        crate::commands::start_record,
        crate::commands::stop_record,
        crate::live_follow::live_follow_status,
        crate::live_follow::install_live_follow,
        crate::live_follow::remove_live_follow,
        crate::live_follow::start_live_follow,
        crate::live_follow::stop_live_follow,
        crate::live_follow::live_follow_new_take,
        crate::commands::mark_false_take,
        crate::commands::step_scene,
        crate::commands::set_slate,
        crate::commands::set_project,
        crate::commands::sync_tracks,
        crate::commands::set_track_arm,
        crate::commands::set_track_solo,
        crate::commands::set_track_name,
        crate::commands::set_track_input_source,
        crate::commands::retag_take_metadata,
        crate::take_batch::get_track_names_of,
        crate::take_batch::edit_takes,
        crate::commands::trash_take,
        crate::commands::set_pre_roll_secs,
        crate::commands::get_always_record_config,
        crate::commands::set_always_record_config,
        crate::commands::get_always_record_status,
        crate::rescue_commands::rescue_missed_take,
        crate::rescue_commands::rescue_missed_take_by_tc,
        crate::monitor_commands::set_track_dsp,
        crate::snapshots::get_snapshot,
        crate::snapshots::recall_snapshot,
        crate::monitor_commands::set_monitor_state,
        crate::audio_output::list_output_devices,
        crate::audio_output::get_output_matrix_state,
        crate::audio_output::set_hardware_output_enabled,
        crate::audio_output::set_bus_output_route,
        crate::audio_output::set_output_bus_options,
        crate::audio_output::set_track_mix_send,
        crate::talk_commands::set_talk,
        crate::talk_commands::sync_beep,
        crate::talk_commands::set_talkback_input,
        crate::talk_commands::set_slate_track,
        crate::waveform_popout_bridge::read_take_waveform,
        crate::companion_bridge::get_companion_info,
        crate::companion_bridge::set_companion_enabled,
        crate::bridges::get_bridges,
        crate::bridges::get_radio,
        crate::bridges::get_console_colors,
        crate::bridges::take_console_names,
        crate::bridges::set_bridges,
        crate::bridges::learn_midi_key,
        crate::bridges::forget_midi_key,
        crate::two_programs::get_two_programs,
        crate::two_programs::set_two_programs,
        crate::companion_bridge::set_companion_view_without_pin,
        crate::companion_sides::push_companion_sides,
        crate::control_playback_bridge::detect_wav_bpm,
        crate::control_playback_bridge::save_live_time_machine,
        crate::commands::clear_all_clips,
        crate::commands::toggle_tone,
        crate::commands::request_ui_close,
        crate::commands::export_report,
        crate::roll_delivery::view::get_roll_delivery,
        crate::roll_delivery::view::write_roll_lists,
        crate::roll_delivery::eject::eject_drive,
        crate::cards::commands::get_cards,
        crate::cards::commands::order_card,
        crate::third_copy::get_third,
        crate::third_copy::order_third,
        crate::take_listen::get_take_check,
        crate::take_listen::check_take,
        crate::take_listen::set_take_check,
        crate::roll_delivery::pack::make_wrap_pack,
        crate::roll_delivery::placed::look_for_packs,
        crate::roll_delivery::placed::place_packs,
        crate::roll_delivery::pack::cancel_wrap_pack,
        crate::commands::run_preflight_audit,
        crate::driver_watch::measure_drivers,
        crate::driver_watch::stop_measuring_drivers,
        crate::commands::list_audio_devices,
        crate::commands::select_audio_device,
        crate::commands::set_audio_format,
        crate::commands::restart_audio_driver,
        crate::tc_commands::set_tc_config,
        crate::tc_commands::tc_action,
        crate::auto_roll::set_auto_roll,
        crate::commands::set_meter_ballistics,
        crate::commands::get_storage_paths,
        crate::show_commands::set_storage_paths,
        crate::show_commands::get_window_items,
        crate::show_commands::keep_window_items,
        crate::show_commands::get_strict_nda,
        crate::show_commands::set_strict_nda,
        crate::commands::play_take,
        crate::commands::stop_playback,
        crate::runtime_bridge::get_runtime_env,
        crate::runtime_bridge::check_for_updates,
        crate::runtime_bridge::open_release_page,
        crate::update_install::install_update,
        crate::runtime_bridge::get_whisper_models,
        crate::runtime_bridge::install_whisper_model,
        crate::runtime_bridge::delete_whisper_model,
        crate::m7_bridge::import_sides_document,
        crate::m7_bridge::import_sides_pdf_bytes,
        crate::m7_bridge::import_callsheet_csv,
        crate::m7_bridge::export_take_transcript_srt,
        crate::transcribe_queue::load_take_transcripts,
        crate::transcribe_queue::transcribe_take,
        crate::transcribe_queue::speech_engine_ready,
        crate::sides_session::save_sides_session,
        crate::sides_session::load_sides_session,
        crate::sides_session::save_sides_pdf,
        crate::sides_session::load_sides_pdf,
        crate::songs::keep_song,
        crate::songs::load_song,
        crate::songs::forget_song,
        crate::play_out::get_play_to,
        crate::play_out::set_play_to,
        crate::play_out::load_sound,
        crate::play_out::forget_sound,
        crate::play_out::forget_all_sounds,
        crate::play_out::play_sound,
        crate::play_out::stop_sound,
        crate::play_out::playing_sounds,
        crate::play_out::play_beat,
    ]
}

#[cfg(test)]
#[path = "app_core_tests.rs"]
mod tests;
