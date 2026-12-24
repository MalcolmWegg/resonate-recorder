#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if resonate_desktop_lib::was_a_driver_trial() {
        return;
    }
    resonate_desktop_lib::run();
}
