//! Change many takes at once: all of them or none. The files follow in the background, like
//! those of a single edit.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use rr_bwf::read_metadata;
use serde::Deserialize;
use tauri::State;

use crate::cart::commands::{lock_engine, SharedEngine};
use crate::cart::types::{FullStateDto, TakeDto};
use crate::takes::take_ops_bridge::{edit_take, RetagTakeReq};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotesHow {
    /// Instead of what is there.
    #[default]
    Replace,
    /// Behind what is there.
    Add,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Rename {
    pub from: String,
    pub to: String,
}

/// What is not there stays as it is in each take.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BatchEditReq {
    pub take_ids: Vec<String>,
    pub scene: Option<String>,
    pub roll: Option<String>,
    pub notes: Option<String>,
    pub notes_how: NotesHow,
    pub circled: Option<bool>,
    pub wild_track: Option<bool>,
    pub false_take: Option<bool>,
    /// In every take that has a track of the old name.
    pub track_names: Vec<Rename>,
}

type Names = HashMap<String, Vec<String>>;

/// Names of the tracks in a take's file. The log of an older version does not have them.
fn names_in_file(take: &TakeDto) -> Option<Vec<String>> {
    let meta = read_metadata(take.file_path.as_deref()?).ok()?;
    Some(meta.ixml?.tracks.into_iter().map(|t| t.name).collect())
}

fn names_of(takes: &[TakeDto]) -> Names {
    takes
        .iter()
        .map(|t| {
            let known = (!t.track_names.is_empty()).then(|| t.track_names.clone());
            let names = known.or_else(|| names_in_file(t)).unwrap_or_default();
            (t.id.clone(), names)
        })
        .collect()
}

fn filled(what: &str, text: Option<String>) -> Result<Option<String>, String> {
    match text.map(|t| t.trim().to_owned()) {
        Some(t) if t.is_empty() => Err(format!("{what} cannot be empty")),
        t => Ok(t),
    }
}

fn new_notes(old: &str, req: &BatchEditReq) -> Option<String> {
    let text = req.notes.as_deref()?.trim();
    Some(match req.notes_how {
        NotesHow::Add if !old.trim().is_empty() => match text {
            "" => old.to_owned(),
            _ => format!("{}; {text}", old.trim_end()),
        },
        _ => text.to_owned(),
    })
}

/// The takes as they are after the change, and the rolls that are touched by it.
fn apply(
    state: &mut FullStateDto,
    mut req: BatchEditReq,
    names: &Names,
) -> Result<(Vec<TakeDto>, HashSet<String>), String> {
    req.scene = filled("the scene", req.scene)?;
    req.roll = filled("the roll", req.roll)?;
    for r in &mut req.track_names {
        r.to = r.to.trim().to_owned();
        if r.to.is_empty() {
            return Err(format!("the new name of {} is empty", r.from));
        }
    }
    if req.circled == Some(true) && req.false_take == Some(true) {
        return Err("a take cannot be circled and false".into());
    }
    let ids: HashSet<&str> = req.take_ids.iter().map(String::as_str).collect();
    let found = state.takes.iter().filter(|t| ids.contains(t.id.as_str()));
    if ids.is_empty() || found.count() != ids.len() {
        return Err("the take list has changed. Choose the takes again".into());
    }
    let chosen: Vec<TakeDto> = (state.takes.iter())
        .filter(|t| ids.contains(t.id.as_str()))
        .cloned()
        .collect();
    let mut rolls = HashSet::new();
    let mut done = Vec::with_capacity(chosen.len());
    for take in chosen {
        let old = names.get(&take.id).cloned().unwrap_or_default();
        let renamed = |n: &String| req.track_names.iter().find(|r| r.from == *n);
        let new: Vec<String> = (old.iter())
            .map(|n| renamed(n).map_or(n, |r| &r.to).clone())
            .collect();
        let changed = edit_take(
            state,
            RetagTakeReq {
                take_id: take.id.clone(),
                scene: req.scene.clone(),
                roll: req.roll.clone(),
                notes: new_notes(&take.notes, &req),
                circled: req.circled,
                wild_track: req.wild_track,
                false_take: req.false_take,
                track_names: (new != old).then_some(new),
                take: None,
            },
        )?;
        rolls.extend([take.roll, changed.roll.clone()]);
        done.push(changed);
    }
    Ok((done, rolls))
}

fn chosen(shared: &SharedEngine, ids: &[String]) -> Result<Vec<TakeDto>, String> {
    let g = shared.0.lock().map_err(|e| e.to_string())?;
    let takes = g.state.takes.iter().filter(|t| ids.contains(&t.id));
    Ok(takes.cloned().collect())
}

/// Every track name in these takes, once, in the order of the tracks.
#[tauri::command(async)]
pub fn get_track_names_of(
    engine: State<'_, SharedEngine>,
    take_ids: Vec<String>,
) -> Result<Vec<String>, String> {
    let takes = chosen(&engine, &take_ids)?;
    let names = names_of(&takes);
    let mut seen = HashSet::new();
    Ok(takes
        .iter()
        .flat_map(|t| names.get(&t.id).cloned().unwrap_or_default())
        .filter(|n| seen.insert(n.clone()))
        .collect())
}

/// Also while the next take rolls: the files follow after STOP.
#[tauri::command(async)]
pub fn edit_takes(engine: State<'_, SharedEngine>, req: BatchEditReq) -> Result<String, String> {
    // Reads files, so it comes before the engine is held.
    let names = match req.track_names.as_slice() {
        [] => Names::new(),
        _ => names_of(&chosen(&engine, &req.take_ids)?),
    };
    let mut guard = lock_engine(&engine)?;
    let (takes, rolls) = apply(&mut guard.state, req, &names)?;
    let dir = PathBuf::from(guard.recorder_primary_dir());
    crate::takes::persistence_bridge::persist_takes(&takes, &guard.state, &dir);
    for roll in &rolls {
        guard.roll_changed(roll);
    }
    guard.bump_state_rev();
    let count = match takes.len() {
        1 => "1 take".to_owned(),
        n => format!("{n} takes"),
    };
    let msg = if guard.is_recording() {
        format!("{count} changed, the files follow after STOP")
    } else {
        format!("{count} changed, writing it into the files")
    };
    drop(guard);
    let ids = takes.into_iter().map(|t| t.id).collect();
    crate::takes::take_verify::spawn_retags(Arc::clone(&engine.0), ids);
    Ok(msg)
}

#[cfg(test)]
#[path = "take_batch_tests.rs"]
mod tests;
