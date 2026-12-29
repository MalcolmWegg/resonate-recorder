//! Which drive is behind a recording folder. A letter or a folder says nothing about that:
//! after a change of cards, another drive may be there under the same name.
//!
//! A drive is remembered when it is first seen. Another one in its place is announced, and
//! taken for the right one once a take has been recorded on it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::cart::engine_bridge::DesktopEngine;
use crate::drives::roll_delivery::{mounted, Volume};
use crate::system::app_settings;
use crate::system::stay_alive::{lock, start};

/// Another drive hangs where a known one was.
pub const BANNER_DRIVE_SWAPPED: &str = "DRIVE_SWAPPED";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Drive {
    pub id: String,
    pub label: String,
}

/// The drive behind each folder.
pub type Drives = BTreeMap<PathBuf, Drive>;

#[derive(Debug, Default)]
pub struct Known {
    drives: Drives,
    /// A take rolls, or has rolled, on what is there now.
    rolled: bool,
    /// Drives that are gone from their folder and hang somewhere else.
    moved: BTreeMap<PathBuf, PathBuf>,
}

/// The search for drives that are gone. One at a time: a drive may hang.
#[derive(Debug, Default)]
pub struct Search(Option<Receiver<Vec<Volume>>>);

impl Search {
    /// What the last search found, if it is done. Then the next one begins.
    fn turn(&mut self) -> Option<Vec<Volume>> {
        let found = match self.0.as_ref().map(Receiver::try_recv) {
            Some(Err(TryRecvError::Empty)) => return None,
            Some(Ok(found)) => Some(found),
            Some(Err(TryRecvError::Disconnected)) | None => None,
        };
        let (tx, rx) = mpsc::channel();
        let begun = start("drive-search", move || {
            let _ = tx.send(mounted());
        });
        self.0 = begun.map(|_| rx);
        found
    }
}

fn called(label: &str, id: &str) -> String {
    if label.is_empty() {
        format!("the drive without a name ({id})")
    } else {
        format!("\"{label}\" ({id})")
    }
}

impl Known {
    pub fn load(&mut self) {
        self.drives = app_settings::load().drives;
    }

    /// For the end of a sentence about a missing drive.
    pub fn where_now(&self, folder: &Path) -> String {
        let at = self.moved.get(folder);
        at.map(|at| format!(" (that drive is now at {})", at.display()))
            .unwrap_or_default()
    }

    /// What is there now, compared with what was. Returns the words for each drive swapped.
    fn compare(&mut self, seen: &[(PathBuf, Option<Volume>)], recording: bool) -> Vec<String> {
        // A swap is accepted when the take on it is over, so the warning stays while it rolls.
        let accept = self.rolled && !recording;
        self.rolled = recording;
        let mut swapped = Vec::new();
        for (i, (folder, volume)) in seen.iter().enumerate() {
            let Some(v) = volume else { continue };
            let now = Drive {
                id: v.id.clone(),
                label: v.label.clone(),
            };
            match self.drives.get(folder) {
                Some(was) if was.id != now.id && !accept => {
                    let name = if i == 0 { "MAIN" } else { "BACKUP" };
                    swapped.push(format!(
                        "{name} DRIVE IS ANOTHER ONE: {} is there now, before it was {} ({})",
                        called(&now.label, &now.id),
                        called(&was.label, &was.id),
                        folder.display()
                    ));
                }
                _ => {
                    self.drives.insert(folder.clone(), now);
                }
            }
        }
        swapped
    }

    fn find_moved(&mut self, gone: &[PathBuf], there: &[Volume]) {
        let find = |folder: &PathBuf| {
            let was = self.drives.get(folder)?;
            let now = there.iter().find(|v| v.id == was.id)?;
            // Still in its place: then the folder is gone and not the drive.
            (!folder.starts_with(&now.at)).then(|| (folder.clone(), now.at.clone()))
        };
        self.moved = gone.iter().filter_map(find).collect();
    }
}

/// One look at the drives, on the thread that asks them.
pub fn look(
    shared: &Arc<Mutex<DesktopEngine>>,
    seen: &[(PathBuf, Option<Volume>)],
    search: &mut Search,
) {
    let gone: Vec<PathBuf> = (seen.iter())
        .filter(|(_, v)| v.is_none())
        .map(|(f, _)| f.clone())
        .collect();
    let found = if gone.is_empty() { None } else { search.turn() };
    let new = {
        let mut g = lock(shared);
        if gone.is_empty() {
            g.copies.known.moved.clear();
        } else if let Some(found) = found {
            g.copies.known.find_moved(&gone, &found);
        }
        g.drives_seen(seen)
    };
    if let Some(drives) = new {
        // If this fails, SETTINGS_SAVE says so.
        let _ = app_settings::update(|s| s.drives = drives);
    }
}

impl DesktopEngine {
    /// `Some` = something new to remember.
    fn drives_seen(&mut self, seen: &[(PathBuf, Option<Volume>)]) -> Option<Drives> {
        let before = self.copies.known.drives.clone();
        let recording = self.is_recording();
        let swapped = self.copies.known.compare(seen, recording);
        if swapped.is_empty() {
            self.clear_banner(BANNER_DRIVE_SWAPPED);
        } else {
            self.push_banner("WARNING", BANNER_DRIVE_SWAPPED, &swapped.join(". "));
        }
        (self.copies.known.drives != before).then(|| self.copies.known.drives.clone())
    }
}

#[cfg(test)]
#[path = "drive_identity_tests.rs"]
mod tests;
