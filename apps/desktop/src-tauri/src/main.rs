#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if resonate_desktop_lib::did_a_side_job() {
        return;
    }
    resonate_desktop_lib::run();
}
