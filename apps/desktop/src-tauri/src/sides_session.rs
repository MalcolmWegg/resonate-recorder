//! The loaded sides (script, pinned cues, take links) and the original PDF live inside the
//! project folder (`.resonate/intelligence/`), never in app-wide storage, so they survive a
//! restart, stay with the project, and the pop-out window can load the same session.

use std::path::PathBuf;

use serde_json::Value;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, State};

use crate::commands::SharedEngine;

fn session_dir(engine: &State<'_, SharedEngine>) -> Result<PathBuf, String> {
    let primary = engine
        .0
        .lock()
        .map_err(|_| "engine state poisoned".to_owned())?
        .recorder_primary_dir();
    Ok(PathBuf::from(primary)
        .join(".resonate")
        .join("intelligence"))
}

fn write_atomic(path: &PathBuf, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("save {}: {e}", path.display()))
}

/// Save `{ doc, cues }` (the frontend's own shape) and tell other windows it changed.
#[tauri::command]
pub fn save_sides_session(
    app: AppHandle,
    engine: State<'_, SharedEngine>,
    session: Value,
    origin: String,
) -> Result<(), String> {
    let path = session_dir(&engine)?.join("sides.json");
    let bytes = serde_json::to_vec(&session).map_err(|e| e.to_string())?;
    write_atomic(&path, &bytes)?;
    let _ = app.emit("sides-session-changed", origin);
    Ok(())
}

#[tauri::command]
pub fn load_sides_session(engine: State<'_, SharedEngine>) -> Option<Value> {
    let path = session_dir(&engine).ok()?.join("sides.json");
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// The sides, or the call sheet that came as a PDF of its own.
fn pdf_name(call_sheet: Option<bool>) -> &'static str {
    if call_sheet == Some(true) {
        "call-sheet.pdf"
    } else {
        "sides.pdf"
    }
}

/// Keep the original PDF for after a restart; an empty body removes it. Other windows are
/// told once it is on the drive.
#[tauri::command(async)]
pub fn save_sides_pdf(
    app: AppHandle,
    engine: State<'_, SharedEngine>,
    bytes: Vec<u8>,
    call_sheet: Option<bool>,
) -> Result<(), String> {
    let path = session_dir(&engine)?.join(pdf_name(call_sheet));
    if bytes.is_empty() {
        let _ = std::fs::remove_file(path);
    } else {
        write_atomic(&path, &bytes)?;
    }
    let _ = app.emit("sides-pdf-changed", ());
    Ok(())
}

/// The saved PDF as raw bytes (empty when there is none).
#[tauri::command(async)]
pub fn load_sides_pdf(engine: State<'_, SharedEngine>, call_sheet: Option<bool>) -> Response {
    let bytes = session_dir(&engine)
        .ok()
        .and_then(|d| std::fs::read(d.join(pdf_name(call_sheet))).ok())
        .unwrap_or_default();
    Response::new(bytes)
}
