//! What the ROLL DELIVERY panel shows and asks for.

use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use serde::Serialize;
use tauri::State;

use super::lists::list_path;
use crate::cart::commands::{lock_engine, SharedEngine};
use crate::cart::types::TakeDto;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RollDriveDto {
    pub label: &'static str,
    /// When its checksum list was written, ms since 1970. `None` = it has none.
    pub listed_at_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RollDto {
    pub roll: String,
    pub takes: usize,
    /// Takes that a configured backup drive does not have.
    pub without_backup: usize,
    /// Asked for, and not done yet.
    pub waiting: bool,
    /// The drives that answer.
    pub drives: Vec<RollDriveDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryDto {
    /// What is being done at this moment.
    pub now: Option<String>,
    /// The newest roll first.
    pub rolls: Vec<RollDto>,
}

pub fn view(
    takes: &[TakeDto],
    drives: &[(&'static str, PathBuf)],
    waiting: impl Fn(&str) -> bool,
    now: Option<String>,
) -> DeliveryDto {
    let mut rolls: Vec<RollDto> = Vec::new();
    for t in takes {
        let missing = usize::from(t.mirror_verified == Some(false));
        if let Some(r) = rolls.iter_mut().find(|r| r.roll == t.roll) {
            r.takes += 1;
            r.without_backup += missing;
            continue;
        }
        let listed = |(label, folder): &(&'static str, PathBuf)| RollDriveDto {
            label,
            listed_at_ms: list_path(folder, &t.roll)
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64),
        };
        rolls.push(RollDto {
            roll: t.roll.clone(),
            takes: 1,
            without_backup: missing,
            waiting: waiting(&t.roll),
            drives: drives.iter().map(listed).collect(),
        });
    }
    DeliveryDto { now, rolls }
}

#[tauri::command]
pub async fn get_roll_delivery(engine: State<'_, SharedEngine>) -> Result<DeliveryDto, String> {
    let (takes, drives, owed, now) = {
        let mut g = lock_engine(&engine)?;
        let rooms = g.recorder.rooms();
        let drives: Vec<_> = (["MAIN", "BACKUP"].into_iter().zip(rooms))
            .filter(|(_, (_, room))| room.is_some())
            .map(|(label, (folder, _))| (label, folder))
            .collect();
        let owed = g.copies.owed.rolls.clone();
        (
            g.state.takes.clone(),
            drives,
            owed,
            g.copies.owed.now.clone(),
        )
    };
    // Looks at the drives: never while holding the engine.
    tauri::async_runtime::spawn_blocking(move || {
        view(&takes, &drives, |r| owed.get(r) == Some(&true), now)
    })
    .await
    .map_err(|e| format!("the drives could not be looked at: {e}"))
}

/// Reports and checksum lists for this roll, without going on to another one.
#[tauri::command]
pub fn write_roll_lists(engine: State<'_, SharedEngine>, roll: String) -> Result<(), String> {
    let mut g = lock_engine(&engine)?;
    if !g.state.takes.iter().any(|t| t.roll == roll) {
        return Err(format!("roll {roll} has no takes"));
    }
    g.roll_closed(&roll);
    Ok(())
}
