//! SAFE EJECT: the roll is closed and read back first, then the system lets go of the drive.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::State;

use super::{close_roll, say};
use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::{DesktopEngine, BANNER_BACKUP_FAIL};
use crate::drives::drive_space::BANNER_DRIVE_GONE;
use crate::system::stay_alive::lock;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EjectDto {
    /// False: the roll has a problem, and the drive goes only if it is asked for again.
    pub ejected: bool,
    pub text: String,
}

impl DesktopEngine {
    fn may_eject(&self, folder: &Path) -> Result<(), String> {
        if self.is_recording() {
            return Err("not while recording".into());
        }
        if self.recorder.must_stay_open() {
            return Err(
                "a slow drive is still writing the last take. Try again in a minute".into(),
            );
        }
        let tape = &self.always_record.config;
        let same_drive = || super::platform::mount_of(Path::new(tape.target_dir.trim()));
        if tape.enabled && same_drive().is_some_and(|m| folder.starts_with(m)) {
            return Err("ALWAYS-RECORD writes to this drive. Switch it off first".into());
        }
        Ok(())
    }

    /// Ejected drives are away because they were asked to be: no alarm.
    pub(crate) fn is_ejected(&self, folder: &Path) -> bool {
        self.copies.owed.ejected.iter().any(|(f, _)| f == folder)
    }

    /// The backup drive let the take down. Without surprise if the operator had it ejected.
    pub(crate) fn warn_about_backup(&mut self, why: &str) {
        let folders = self.recorder.folders();
        let ejected = folders.get(1).is_some_and(|f| self.is_ejected(f));
        let text = if ejected {
            "NO BACKUP: the backup drive is ejected. This take is on the main drive only"
        } else {
            why
        };
        self.push_banner("WARNING", BANNER_BACKUP_FAIL, text);
    }

    /// A drive that was gone and answers again is a drive like any other.
    pub(crate) fn watch_ejected(&mut self) {
        let rooms = self.recorder.rooms();
        self.copies.owed.ejected.retain_mut(|(folder, gone)| {
            let there = rooms.iter().any(|(f, room)| f == folder && room.is_some());
            *gone |= !there;
            !(there && *gone)
        });
    }
}

/// Close the open roll, read it back, and take the drive off the computer.
fn safe_eject(
    shared: &Arc<Mutex<DesktopEngine>>,
    backup: bool,
    anyway: bool,
) -> Result<EjectDto, String> {
    let known = lock(shared).copies.owed.known.clone();
    let mut known = super::whole(&known);
    let (folder, rolls) = {
        let mut g = lock(shared);
        let folders = g.recorder.folders();
        let folder = folders.get(usize::from(backup));
        let folder = folder.ok_or("there is no such drive")?.clone();
        g.may_eject(&folder)?;
        let active = g.state.roll.clone();
        g.roll_closed(&active);
        // Those only changed come first in line too: their lists would be out of date.
        (folder, std::mem::take(&mut g.copies.owed.rolls))
    };
    super::platform::can_eject(&folder)?;
    let mut problems = Vec::new();
    let mut left = rolls.into_iter();
    while let Some((roll, asked)) = left.next() {
        let Some(result) = close_roll(shared, &mut known, &roll, asked) else {
            let mut g = lock(shared);
            g.copies
                .owed
                .rolls
                .extend(std::iter::once((roll, asked)).chain(left));
            return Err("a take began, so the drive stays".into());
        };
        problems.extend(result);
    }
    if !problems.is_empty() && !anyway {
        return Ok(EjectDto {
            ejected: false,
            text: problems.join(". "),
        });
    }
    lock(shared).may_eject(&folder)?;
    say(shared, Some("Letting go of the drive".into()));
    super::platform::eject(&folder)?;
    let mut g = lock(shared);
    g.copies.owed.ejected.push((folder.clone(), false));
    let rooms = g.recorder.rooms().into_iter();
    let rooms = rooms.map(|(f, room)| (f.clone(), room.filter(|_| f != folder)));
    let rooms = rooms.collect();
    g.clear_banner(BANNER_DRIVE_GONE);
    g.drives_answered(rooms);
    Ok(EjectDto {
        ejected: true,
        text: format!("{} can be taken out", folder.display()),
    })
}

/// `drive`: MAIN or BACKUP. `anyway`: in spite of a problem that was shown.
#[tauri::command]
pub async fn eject_drive(
    engine: State<'_, SharedEngine>,
    drive: String,
    anyway: bool,
) -> Result<EjectDto, String> {
    let shared = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || {
        crate::drives::cards::hold(&shared, true);
        let done = safe_eject(&shared, drive == "BACKUP", anyway);
        crate::drives::cards::hold(&shared, false);
        say(&shared, None);
        done
    })
    .await
    .map_err(|e| format!("eject failed: {e}"))?
}

/// `(folder, was away since)`
pub type Ejected = Vec<(PathBuf, bool)>;
