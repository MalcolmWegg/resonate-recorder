//! What the screens ask for and show.

use serde::Serialize;
use tauri::State;

use super::{Found, FoundDto, Order, SetDto, SETS};
use crate::cart::commands::{lock_engine, SharedEngine};
use crate::cart::engine_bridge::DesktopEngine;

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardsDto {
    /// Everything that is in and could be a card.
    pub found: Vec<FoundDto>,
    pub sets: Vec<SetDto>,
}

impl DesktopEngine {
    pub(super) fn card_dto(&self, f: &Found, set: Option<usize>) -> FoundDto {
        let gb = |bytes: u64| (bytes as f64 / GB * 10.0).round() / 10.0;
        FoundDto {
            id: f.volume.id.clone(),
            label: f.volume.label.clone(),
            at: f.volume.at.display().to_string(),
            file_system: f.volume.file_system.clone(),
            free_gb: gb(f.free),
            total_gb: gb(f.total),
            minutes_left: f.free / self.recording_bytes_per_sec().max(1) / 60,
            set,
        }
    }

    fn cards_view(&self) -> CardsDto {
        let set_of = |id: &str| {
            let is = |s: &super::Set| s.show.card.as_ref().is_some_and(|c| c.id == id);
            self.copies.cards.sets.iter().position(is).map(|n| n + 1)
        };
        let found = self.copies.cards.found.iter();
        CardsDto {
            found: found
                .map(|f| self.card_dto(f, set_of(&f.volume.id)))
                .collect(),
            sets: self
                .copies
                .cards
                .sets
                .iter()
                .map(|s| s.show.clone())
                .collect(),
        }
    }

    pub(super) fn order_card(&mut self, set: usize, order: Order) -> Result<(), String> {
        if !(1..=SETS).contains(&set) {
            return Err("there is no such set of cards".into());
        }
        if matches!(order, Order::Format { .. }) && self.is_recording() {
            return Err("Stop the take first".into());
        }
        if let Order::Use { id } | Order::Format { id, .. } = &order {
            if !self.copies.cards.found.iter().any(|f| f.volume.id == *id) {
                return Err("this card is not in the computer any more".into());
            }
            let other = &self.copies.cards.sets[SETS - set];
            if other.show.card.as_ref().is_some_and(|c| c.id == *id) {
                return Err(format!("this is CARD {} already", SETS - set + 1));
            }
        }
        let set = &mut self.copies.cards.sets[set - 1];
        set.show.said = None;
        set.order = Some(order);
        Ok(())
    }
}

#[tauri::command]
pub fn get_cards(engine: State<'_, SharedEngine>) -> Result<CardsDto, String> {
    Ok(lock_engine(&engine)?.cards_view())
}

/// `set`: 1 or 2. The answer comes with [`get_cards`].
#[tauri::command]
pub fn order_card(engine: State<'_, SharedEngine>, set: usize, order: Order) -> Result<(), String> {
    lock_engine(&engine)?.order_card(set, order)
}
