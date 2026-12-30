//! The program itself: settings, windows, errors, power, updates.

pub mod app_settings;
pub mod error_log;
pub mod fast_thread;
pub mod hold_memory;
pub mod keep_awake;
pub mod power_watch;
pub mod runtime_bridge;
pub mod safe_file;
pub mod screen;
pub mod show_commands;
pub mod show_settings;
pub mod single_instance;
pub mod stay_alive;
pub mod two_programs;
pub mod update_install;
#[cfg(windows)]
mod used_pages;
pub mod waveform_popout_bridge;
pub mod web_guard;
pub mod window_data;
