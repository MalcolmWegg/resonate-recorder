//! Live script follow: a streaming recogniser listens to the program mix while rolling and
//! the sides highlight follows the actors (see `worker.rs`). The recogniser pack is an
//! optional download (`rr_storage::live_follow_pack`); without it the UI keeps the
//! meter-driven follow.

pub mod ffi;
pub mod worker;

use std::sync::{Arc, Mutex};

use rr_intelligence::ScriptLine;
use rr_storage::{
    install_live_follow_pack, live_follow_pack_status, remove_live_follow_pack,
    resolve_current_exe_paths, LiveFollowPackStatus,
};
use serde::Deserialize;
use tauri::State;

use crate::cart::commands::SharedEngine;
use worker::LiveFollowWorker;

/// The running listener, if any.
#[derive(Default)]
pub struct LiveFollowState(pub Mutex<Option<LiveFollowWorker>>);

/// A spoken line of the script, as the sides panel has it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptLineDto {
    pub scene: String,
    pub element_id: String,
    pub character: String,
    pub text: String,
}

fn models_dir() -> std::path::PathBuf {
    resolve_current_exe_paths(None, false).models_dir
}

#[tauri::command]
pub fn live_follow_status() -> LiveFollowPackStatus {
    live_follow_pack_status(&models_dir())
}

/// Download and verify the recogniser pack (~60 MB). Runs off the UI thread.
#[tauri::command]
pub async fn install_live_follow() -> Result<LiveFollowPackStatus, String> {
    tauri::async_runtime::spawn_blocking(|| install_live_follow_pack(&models_dir()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn remove_live_follow(lf: State<'_, LiveFollowState>) -> Result<bool, String> {
    // Waited for without the lock: REC asks for it too, on the window's thread.
    let listener = lf.0.lock().ok().and_then(|mut g| g.take());
    drop(listener);
    remove_live_follow_pack(&models_dir()).map_err(|e| e.to_string())
}

/// Start (or restart) listening for `scene`. Returns false when the pack is not installed.
#[tauri::command]
pub fn start_live_follow(
    engine: State<'_, SharedEngine>,
    lf: State<'_, LiveFollowState>,
    scene: String,
    lines: Vec<ScriptLineDto>,
) -> Result<bool, String> {
    let pack = live_follow_pack_status(&models_dir());
    if !pack.installed || lines.is_empty() {
        return Ok(false);
    }
    let lines: Vec<ScriptLine> = lines
        .into_iter()
        .map(|l| ScriptLine {
            scene: l.scene,
            element_id: l.element_id,
            character: l.character,
            text: l.text,
        })
        .collect();
    let mut g =
        lf.0.lock()
            .map_err(|_| "live follow state poisoned".to_owned())?;
    let before = g.take();
    *g = Some(LiveFollowWorker::start(
        before,
        Arc::clone(&engine.0),
        scene,
        lines,
        pack,
    ));
    Ok(true)
}

/// Called when a take starts: clears the script position without restarting the listener.
#[tauri::command]
pub fn live_follow_new_take(lf: State<'_, LiveFollowState>) -> Result<(), String> {
    if let Ok(g) = lf.0.lock() {
        if let Some(w) = g.as_ref() {
            w.new_take();
        }
    }
    Ok(())
}

#[tauri::command]
pub fn stop_live_follow(lf: State<'_, LiveFollowState>) -> Result<(), String> {
    if let Ok(g) = lf.0.lock() {
        if let Some(w) = g.as_ref() {
            w.stop();
        }
    }
    Ok(())
}
