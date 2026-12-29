//! Copies on SD cards (or other drives that can be taken out), made after each take: two sets of
//! cards, one for the DIT and one to keep. The recorder itself never waits for a card.
//!
//! A card is used only after the operator has said so once; then it is known again wherever it is
//! put in. A take goes whole onto one card. When it does not fit, it waits for the next one.

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::cart::engine_bridge::DesktopEngine;
use crate::drives::roll_delivery::{can_eject, mount_of, mounted, Volume};
use crate::system::stay_alive::{keep_doing, lock};

mod book;
#[cfg(test)]
mod cards_tests;
mod care;
mod check;
pub mod commands;
mod copy;
mod follow;
mod work;

// The third drive (`third_copy`) is copied to in the same way.
pub(crate) use book::{key, Entry};
pub(crate) use check::words;
pub(crate) use copy::{job_for, on, Failed, Job, INCOMING, SPARE};
pub(crate) use work::pace;

pub const SETS: usize = 2;
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// A card may hang. The drive says itself then that a file is open on it.
const LONGEST_HOLD: Duration = Duration::from_secs(10);
const FIND_EVERY: Duration = Duration::from_secs(2);

/// A card that is in the computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub volume: Volume,
    pub free: u64,
    pub total: u64,
}

/// What the operator wants from a set.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Order {
    /// Copy to this card from now on.
    Use { id: String },
    /// Everything of the show, also what is on an earlier card.
    CopyAll,
    /// Look at the card again after a fault.
    Again,
    /// `anyway`: in spite of a problem that was shown.
    #[serde(rename_all = "camelCase")]
    Eject { anyway: bool },
    /// Leave this card alone from now on. Nothing on it is touched.
    Forget,
    /// Delete everything on the card, and use it for this set. `typed`: see [`care::password`].
    Format {
        id: String,
        name: String,
        typed: String,
    },
    /// Copy a take already while it rolls, or only after it.
    Live { on: bool },
    /// Write and read a longer file.
    Speed,
    /// Fill an empty card and read it back. Takes as long as filling it does, twice.
    FullTest,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetDto {
    /// `NONE`, `READY`, `BUSY`, `FULL` or `FAULT`.
    pub state: &'static str,
    pub card: Option<FoundDto>,
    /// What is being done at this moment.
    pub now: Option<String>,
    /// Takes on the card that is in, and takes that are on no card of this set.
    pub on_card: usize,
    pub waiting: usize,
    /// Takes changed since they were copied to a card that is out.
    pub outdated: usize,
    pub problems: Vec<String>,
    /// Takes are copied already while they roll.
    pub live: bool,
    pub speed: Option<check::Speed>,
    /// The answer to the last order.
    pub said: Option<Said>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Said {
    pub ok: bool,
    /// It is done if it is asked for again.
    pub again: bool,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundDto {
    pub id: String,
    pub label: String,
    pub at: String,
    pub file_system: String,
    pub free_gb: f64,
    pub total_gb: f64,
    pub minutes_left: u64,
    /// 1 or 2, if it belongs to a set.
    pub set: Option<usize>,
}

#[derive(Debug, Default)]
pub struct Set {
    pub order: Option<Order>,
    pub show: SetDto,
    /// Files of the main drive may be open.
    pub reads: bool,
}

#[derive(Debug, Default)]
pub struct Cards {
    pub found: Vec<Found>,
    pub sets: [Set; SETS],
    /// Goes up when a card is ejected. What was found before that is out of date.
    pub ejected: u64,
    /// The main drive is about to be ejected: nothing may be open on it.
    pub hold: bool,
}

pub fn watch(shared: &Arc<Mutex<DesktopEngine>>) {
    keep_doing("card-finder", Arc::clone(shared), |shared| {
        std::thread::sleep(FIND_EVERY);
        let (used, ejected) = {
            let g = lock(shared);
            (g.folders_in_use(), g.copies.cards.ejected)
        };
        // A card that hangs holds up this thread and nothing else.
        let found = find(&used);
        let mut g = lock(shared);
        if g.copies.cards.ejected == ejected {
            g.copies.cards.found = found;
        }
        drop(g);
        ControlFlow::Continue(())
    });
    for set in 0..SETS {
        let mut worker = work::Worker::new(set);
        keep_doing(&format!("card-{}", set + 1), Arc::clone(shared), move |s| {
            std::thread::sleep(LOOK_EVERY);
            worker.round(s);
            ControlFlow::Continue(())
        });
    }
}

/// The main drive is to be ejected: wait until no copy has a file of it open.
pub fn hold(shared: &Arc<Mutex<DesktopEngine>>, on: bool) {
    lock(shared).copies.cards.hold = on;
    let begun = Instant::now();
    while on && begun.elapsed() < LONGEST_HOLD {
        let g = lock(shared);
        if g.copies.cards.sets.iter().all(|s| !s.reads) && !g.copies.third.reads {
            return;
        }
        drop(g);
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Everything that can be taken out and is not used for something else.
fn find(used: &[PathBuf]) -> Vec<Found> {
    let used: Vec<PathBuf> = used.iter().filter_map(|f| mount_of(f)).collect();
    let mut found: Vec<Found> = Vec::new();
    for volume in mounted() {
        let known = found.iter().any(|f| f.volume.id == volume.id);
        if known || used.contains(&volume.at) || can_eject(&volume.at).is_err() {
            continue;
        }
        if let Ok((free, total)) = rr_storage::query_disk_space(&volume.at) {
            found.push(Found {
                volume,
                free,
                total,
            });
        }
    }
    found
}

impl DesktopEngine {
    /// Folders on drives that are never a card.
    fn folders_in_use(&self) -> Vec<PathBuf> {
        let mut used = self.recorder.folders();
        let tape = &self.always_record.config;
        if tape.enabled {
            used.push(PathBuf::from(tape.target_dir.trim()));
        }
        if !self.copies.third.place.dir.is_empty() {
            used.push(PathBuf::from(&self.copies.third.place.dir));
        }
        used
    }
}
