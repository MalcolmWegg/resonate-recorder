//! Which takes go on the card, and the copying of them.

use super::super::book::{key, Card};
use super::super::check::{check, words, QUICK_MB};
use super::super::copy::{job_for, on, Failed, Job};
use super::super::follow::Follower;
use super::{go_on, Now, Shared, Worker};
use crate::cart::types::{FullStateDto, TakeDto};
use crate::drives::roll_delivery::{has_lists, stamp_of, write_on_card};
use crate::system::stay_alive::lock;
use std::path::Path;

/// Is the take still called what it is called on the card?
pub(super) fn on_same_path(take: &TakeDto, file: &str) -> bool {
    let path = take.file_path.as_deref().unwrap_or_default();
    let end = Path::new(file);
    Path::new(path).ends_with(end)
}

pub(super) fn rolls(state: &FullStateDto, card: &Card) -> Vec<String> {
    let of_takes = state
        .takes
        .iter()
        .filter(|t| card.takes.contains_key(&key(t)));
    // A roll whose takes went to another one still has its lists here.
    let mut rolls: Vec<String> = of_takes
        .map(|t| t.roll.clone())
        .chain(card.lists.keys().cloned())
        .collect();
    rolls.sort();
    rolls.dedup();
    rolls
}

impl Worker {
    /// Bring over what the take that rolls has got since the last round.
    pub(super) fn follow_take(&mut self, shared: &Shared, now: &Now) {
        let full = |c: &&Card| c.id == now.card.volume.id && c.full;
        let Some(file) = now.rolls.as_ref().filter(|_| self.book.live) else {
            return;
        };
        if self.book.cards.iter().any(|c| full(&c)) {
            return;
        }
        let at = &now.card.volume.at;
        let done = match self.follows.take().filter(|f| f.from == *file) {
            Some(f) => Ok(f),
            None => Follower::begin(file, at),
        };
        let done = done.and_then(|mut f| {
            let free = rr_storage::query_disk_space(at).map_or(0, |(free, _)| free);
            let on = f.catch_up(free, &mut go_on(shared, self.set))?;
            Ok((f, on))
        });
        match done {
            Ok((f, true)) => self.follows = Some(f),
            // It does not fit. After the take it goes onto the next card, whole.
            Ok((f, false)) => {
                let _ = std::fs::remove_file(&f.to);
                if let Some(card) = self.book.card(&now.card.volume.id) {
                    card.full = true;
                }
                self.save(shared);
            }
            Err(e) if !file.is_file() => {
                // The recording drive has a problem of its own, and says so.
                let _ = e;
            }
            Err(e) => {
                self.broke = true;
                self.pulled = std::fs::metadata(at).is_err();
                self.checked = Some((now.card.volume.id.clone(), Err(words(&e))));
            }
        }
    }

    /// Looks at a card that was just put in.
    pub(super) fn is_fit(&mut self, shared: &Shared, now: &Now) -> bool {
        let id = &now.card.volume.id;
        if self.checked.as_ref().is_none_or(|(c, _)| c != id) {
            self.now(shared, "Checking the card".into());
            let result = check(&now.card.volume.at, QUICK_MB, &mut go_on(shared, self.set));
            let result = match result {
                Ok(None) => return false,
                Ok(Some(speed)) => Ok(speed),
                Err(why) => Err(why),
            };
            self.checked = Some((id.clone(), result));
        }
        matches!(&self.checked, Some((_, Ok(_))))
    }

    /// The takes that belong onto this card and are not on it as they are now, oldest first.
    pub(super) fn due<'a>(&self, now: &'a Now) -> Vec<(&'a TakeDto, Job)> {
        let id = &now.card.volume.id;
        let Some(card) = self.book.cards.iter().find(|c| c.id == *id) else {
            return Vec::new();
        };
        let wanted = |t: &&TakeDto| match (card.takes.get(&key(t)), &t.sha256) {
            (Some(there), Some(sha)) => there.sha256 != *sha || !on_same_path(t, &there.file),
            (Some(_), None) => false,
            (None, _) => !card.full && (card.all || !self.book.is_elsewhere(&key(t), id)),
        };
        let takes = now.state.takes.iter().rev().filter(wanted);
        takes
            .filter_map(|t| Some((t, job_for(t, &now.folders)?)))
            .collect()
    }

    /// False = it was stopped, or the card is not to be used.
    pub(super) fn copy_takes(&mut self, shared: &Shared, now: &Now) -> bool {
        let (id, at) = (now.card.volume.id.clone(), &now.card.volume.at);
        let mut free = now.card.free;
        let due = self.due(now);
        self.problems
            .retain(|(t, _)| due.iter().any(|(d, _)| d.id == *t));
        let count = due.len();
        for (n, (take, job)) in due.into_iter().enumerate() {
            if self.problems.iter().any(|(t, _)| *t == take.id) {
                continue;
            }
            let was = (self.book.card(&id)).and_then(|c| c.takes.get(&key(take)).cloned());
            self.now(
                shared,
                format!("Copying {} ({} of {count})", take.filename, n + 1),
            );
            free += self.end_of_follow(shared, &job, free);
            let done = match job.room(free, now.card.total, &now.card.volume.file_system) {
                Some(why) => Err(why),
                None => job.run(
                    at,
                    was.as_ref(),
                    &mut self.known,
                    &mut go_on(shared, self.set),
                ),
            };
            match done {
                Ok(_) => {
                    if let Some(card) = self.book.card(&id) {
                        card.takes.insert(key(take), job.want);
                    }
                    self.save(shared);
                    free = rr_storage::query_disk_space(at).map_or(free, |(f, _)| f);
                }
                Err(Failed::Stopped) => return false,
                Err(Failed::Full) if was.is_some() => {
                    let why = "it was changed, and there is no room for the new one on this card";
                    self.problems
                        .push((take.id.clone(), format!("{}: {why}", take.filename)));
                }
                Err(Failed::Full) => {
                    if let Some(card) = self.book.card(&id) {
                        card.full = true;
                    }
                    self.save(shared);
                    break;
                }
                Err(Failed::Take(why)) => {
                    // Changed while it was copied: the next round sees it as it is then.
                    let same = |t: &TakeDto| t.id == take.id && t.sha256 == take.sha256;
                    if lock(shared).state.takes.iter().any(same) {
                        self.problems
                            .push((take.id.clone(), format!("{}: {why}", take.filename)));
                    }
                }
                Err(Failed::Card(why)) => {
                    self.broke = true;
                    self.pulled = std::fs::metadata(at).is_err();
                    self.checked = Some((id, Err(why)));
                    return false;
                }
            }
        }
        true
    }

    /// If this take was followed while it rolled: bring over its end. Returns the room its copy
    /// takes up already.
    pub(super) fn end_of_follow(&mut self, shared: &Shared, job: &Job, free: u64) -> u64 {
        let ours = |f: &Follower| f.from == job.from || !f.from.is_file();
        let Some(follower) = self.follows.take_if(|f| ours(f)) else {
            return 0;
        };
        let to = follower
            .to
            .with_file_name(job.from.file_name().unwrap_or_default());
        let _ = follower.finish(&job.from, free, &mut go_on(shared, self.set));
        // Whatever went wrong: the copy is compared now, and made again if it is not the same.
        to.metadata().map_or(0, |m| m.len())
    }

    /// Reports and checksums for the rolls on the card. `all`: also for rolls that go on.
    /// `None` = stopped. Returns what went wrong.
    pub(super) fn write_lists(
        &mut self,
        shared: &Shared,
        now: &Now,
        all: bool,
    ) -> Option<Vec<String>> {
        let (id, at) = (now.card.volume.id.clone(), &now.card.volume.at);
        let card = self.book.card(&id)?.clone();
        let mut problems = Vec::new();
        for roll in rolls(&now.state, &card) {
            let closed = has_lists(std::slice::from_ref(&self.main), &roll);
            if !(all || card.full || closed || card.lists.contains_key(&roll)) {
                continue;
            }
            let stamp = stamp_of(&now.state, &roll, |t| {
                card.takes.get(&key(t)).map(|e| &*e.file)
            });
            if card.lists.get(&roll) == Some(&stamp) {
                continue;
            }
            self.now(
                shared,
                format!("Roll {roll}: writing reports and checksums"),
            );
            let mut there = now.state.clone();
            for t in &mut there.takes {
                let entry = card.takes.get(&key(t));
                t.file_path = entry.map(|e| on(at, &e.file).display().to_string());
                t.backup_path = None;
                t.sha256 = entry.map(|e| e.sha256.clone());
            }
            let mut go_on = go_on(shared, self.set);
            let done = write_on_card(&now.state, &there, &roll, at, &mut self.known, &mut go_on)?;
            if done.is_empty() {
                if let Some(card) = self.book.card(&id) {
                    card.lists.insert(roll, stamp);
                }
                self.save(shared);
            }
            problems.extend(done);
            // What the app itself needs to open the show from this card. Not worth an alarm.
            let _ = std::fs::copy(self.main.join("project.json"), at.join("project.json"));
        }
        Some(problems)
    }
}
