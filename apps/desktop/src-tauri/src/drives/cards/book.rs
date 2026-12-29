//! What is on which card. Kept beside the take list on the main drive, one file for each of the
//! two sets of cards, so a card that comes back after days is known and so is the show it belongs to.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cart::types::TakeDto;
use crate::system::safe_file;

/// One take on a card, as it was when it was copied.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Entry {
    /// Below the root of the card, always with `/`.
    pub file: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Card {
    pub id: String,
    pub label: String,
    /// By [`key`].
    pub takes: BTreeMap<String, Entry>,
    /// Rolls with reports and checksums on it, and for what state of the roll they were written.
    pub lists: BTreeMap<String, String>,
    /// Nothing new goes onto it.
    pub full: bool,
    /// Takes that are on an earlier card of the set go onto this one too.
    pub all: bool,
    /// Formatted since: its takes were handed over, and it never comes back.
    pub gone: bool,
}

/// All cards of one set, the one used last at the end.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub cards: Vec<Card>,
    /// Copy a take already while it rolls.
    pub live: bool,
}

/// Every show counts its takes from tk-0001. The number alone would take the first take of the
/// next show for the one that is on the card already. None of these changes with an edit.
pub fn key(take: &TakeDto) -> String {
    format!("{} {} {:.2}", take.id, take.tc_start, take.duration_secs)
}

pub fn path(main: &Path, set: usize) -> PathBuf {
    main.join(".resonate")
        .join(format!("cards-{}.json", set + 1))
}

impl Book {
    pub fn load(main: &Path, set: usize) -> Self {
        safe_file::read_either(&path(main, set)).unwrap_or_default()
    }

    pub fn save(&self, main: &Path, set: usize) -> Result<(), String> {
        let path = path(main, set);
        // Never create a drive that is not connected.
        std::fs::metadata(main).map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        safe_file::save(&path, self)
    }

    pub fn card(&mut self, id: &str) -> Option<&mut Card> {
        self.cards.iter_mut().find(|c| c.id == id)
    }

    /// Take this card into the set, or go on with it.
    pub fn take_in(&mut self, id: &str, label: &str) {
        let at = self.cards.iter().position(|c| c.id == id);
        let mut card = at.map(|at| self.cards.remove(at)).unwrap_or_default();
        (card.id, card.label) = (id.to_owned(), label.to_owned());
        card.full = false;
        self.cards.push(card);
    }

    /// Is the take on another card than this one?
    pub fn is_elsewhere(&self, take: &str, id: &str) -> bool {
        let mut others = self.cards.iter().filter(|c| c.id != id);
        others.any(|c| c.takes.contains_key(take))
    }
}
