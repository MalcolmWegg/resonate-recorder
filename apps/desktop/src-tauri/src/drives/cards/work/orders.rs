//! What the operator asks for: format, speed test, full test, eject.

use super::super::care;
use super::super::check::check;
use super::{go_on, Now, Shared, Worker};
use crate::drives::roll_delivery::let_go;
use crate::system::stay_alive::lock;

pub(super) const SPEED_MB: usize = 256;

impl Worker {
    pub(super) fn format(&mut self, shared: &Shared, id: &str, name: &str, typed: &str) {
        let (card, used, rolls) = {
            let g = lock(shared);
            let card = g
                .copies
                .cards
                .found
                .iter()
                .find(|f| f.volume.id == id)
                .cloned();
            (card, g.folders_in_use(), g.is_recording())
        };
        let Some(card) = card.filter(|_| !rolls) else {
            return self.say(shared, false, false, "the card was not formatted".into());
        };
        if let Err(why) = care::may_format(&card, typed, &used) {
            return self.say(shared, false, false, why);
        }
        self.now(shared, "Formatting the card".into());
        if let Err(why) = care::format(&card, name) {
            return self.say(shared, false, false, format!("not formatted: {why}"));
        }
        if let Some(old) = self.book.card(id) {
            old.gone = true;
        }
        let new = super::super::find(&used).into_iter().find(|f| {
            f.volume.id != id
                && (f.volume.at == card.volume.at || f.volume.label == care::clean_name(name))
        });
        let mut g = lock(shared);
        g.copies.cards.found.retain(|f| f.volume.id != id);
        let Some(new) = new else {
            drop(g);
            self.save(shared);
            let text = "the card is formatted. Take it out and put it in again".into();
            return self.say(shared, true, false, text);
        };
        g.copies
            .cards
            .found
            .retain(|f| f.volume.id != new.volume.id);
        self.book.take_in(&new.volume.id, &new.volume.label);
        g.copies.cards.found.push(new);
        drop(g);
        (self.checked, self.broke) = (None, false);
        self.problems.clear();
        self.save(shared);
        let text = format!("{} is formatted and empty", self.name());
        self.say(shared, true, false, text);
    }

    pub(super) fn speed(&mut self, shared: &Shared, now: &Now) {
        self.now(shared, "Testing how fast the card is".into());
        let done = check(&now.card.volume.at, SPEED_MB, &mut go_on(shared, self.set));
        let needs = {
            let g = lock(shared);
            g.recording_bytes_per_sec() as f64 / (1024.0 * 1024.0)
        };
        match done {
            Ok(Some(s)) => {
                let (w, r) = (s.write_mb_s, s.read_mb_s);
                let text =
                    format!("Writes {w} MB/s, reads {r} MB/s. Your tracks make {needs:.1} MB/s");
                self.checked = Some((now.card.volume.id.clone(), Ok(s)));
                self.say(shared, true, false, text);
            }
            Ok(None) => self.say(shared, false, false, "the test was stopped".into()),
            Err(why) => self.checked = Some((now.card.volume.id.clone(), Err(why))),
        }
    }

    pub(super) fn full_test(&mut self, shared: &Shared, now: &Now) {
        let tell = |text: String| self.now(shared, text);
        let mut go_on = go_on(shared, self.set);
        match care::full_test(&now.card.volume.at, &tell, &mut go_on) {
            Ok(Some(mb)) => {
                let gb = mb as f64 / 1024.0;
                let text = format!("All {gb:.1} GB came back right. The card is as big as it says");
                self.say(shared, true, false, text);
            }
            Ok(None) => self.say(shared, false, false, "the test was stopped".into()),
            Err(why) => {
                if why.starts_with("IT DOES NOT") {
                    self.checked = Some((now.card.volume.id.clone(), Err(why)));
                } else {
                    self.say(shared, false, false, why);
                }
            }
        }
    }

    pub(super) fn eject(&mut self, shared: &Shared, now: &Now, anyway: bool) {
        if !anyway {
            // Whatever is not on the card yet is brought there first.
            let copied = !self.is_fit(shared, now) || self.copy_takes(shared, now);
            let lists = if copied {
                self.write_lists(shared, now, true)
            } else {
                None
            };
            let why = match lists {
                None => vec!["it was interrupted".to_owned()],
                Some(mut why) => {
                    why.extend(self.problems.iter().map(|(_, p)| p.clone()));
                    if let Some((_, Err(fault))) = &self.checked {
                        why.push(fault.clone());
                    }
                    why
                }
            };
            if !why.is_empty() {
                return self.say(shared, false, true, why.join(". "));
            }
        }
        self.now(shared, "Letting go of the card".into());
        match let_go(&now.card.volume.at) {
            Err(why) => self.say(shared, false, false, why),
            Ok(()) => {
                let id = &now.card.volume.id;
                {
                    let mut g = lock(shared);
                    g.copies.cards.ejected += 1;
                    g.copies.cards.found.retain(|f| f.volume.id != *id);
                }
                // It may be in again before anybody has seen that it was out.
                self.was_in = None;
                self.follows = None;
                let label = &now.card.volume.label;
                let text = format!("{} \"{label}\" can be taken out", self.name());
                self.say(shared, true, false, text);
            }
        }
    }
}
