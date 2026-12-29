//! The thread of one set of cards.

mod takes;

mod orders;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::book::{key, Book, Card};
use super::check::Speed;
use super::copy::INCOMING;
use super::follow::{self, Follower};
use super::{Found, Order, Said, SetDto, Volume};
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::{FullStateDto, TakeDto};
use crate::drives::drive_space::BANNER_DRIVE_SLOW;
use crate::drives::roll_delivery::KnownFiles;
use crate::system::stay_alive::lock;

type Shared = Arc<Mutex<DesktopEngine>>;

const ASK_EVERY: Duration = Duration::from_millis(50);
/// A rest after each megabyte while a take rolls: about 7 MB a second, which no drive notices.
const REST_WHILE_ROLLING: Duration = Duration::from_millis(140);
const WAIT_FOR_DRIVE: Duration = Duration::from_millis(200);

pub struct Worker {
    set: usize,
    /// The recording folder `book` belongs to.
    main: PathBuf,
    book: Book,
    known: KnownFiles,
    /// The card that has been looked at since it was put in, and what came of it.
    checked: Option<(String, Result<Speed, String>)>,
    /// Trouble with single takes on the card that is in, by take.
    problems: Vec<(String, String)>,
    /// The take that rolls, on its way to the card.
    follows: Option<Follower>,
    /// The card that was in, in the last round.
    was_in: Option<Volume>,
    /// A copy went wrong, and the card is still there.
    broke: bool,
    /// A copy was cut off when the card went away.
    pulled: bool,
}

/// What one round works with.
struct Now {
    card: Found,
    state: FullStateDto,
    recording: bool,
    folders: Vec<PathBuf>,
    /// The file of the take that rolls.
    rolls: Option<PathBuf>,
}

/// May the work go on? Slows it down while a take rolls and stops it for an order.
pub(crate) fn pace<'a>(
    shared: &'a Shared,
    order: impl Fn(&DesktopEngine) -> bool + 'a,
) -> impl FnMut() -> bool + 'a {
    let mut asked: Option<Instant> = None;
    let mut rolling = false;
    move || loop {
        if asked.is_none_or(|at| at.elapsed() >= ASK_EVERY) {
            asked = Some(Instant::now());
            let g = lock(shared);
            if g.copies.cards.hold || order(&g) {
                return false;
            }
            rolling = g.is_recording();
            // The recording drive is not keeping up: hands off.
            let slow = g.state.banners.iter().any(|b| b.code == BANNER_DRIVE_SLOW);
            drop(g);
            if rolling && slow {
                std::thread::sleep(WAIT_FOR_DRIVE);
                continue;
            }
        }
        if rolling {
            std::thread::sleep(REST_WHILE_ROLLING);
        }
        return true;
    }
}

fn go_on(shared: &Shared, set: usize) -> impl FnMut() -> bool + '_ {
    pace(shared, move |g| g.copies.cards.sets[set].order.is_some())
}

impl Worker {
    pub fn new(set: usize) -> Self {
        Self {
            set,
            main: PathBuf::new(),
            book: Book::default(),
            known: KnownFiles::default(),
            checked: None,
            problems: Vec::new(),
            follows: None,
            was_in: None,
            broke: false,
            pulled: false,
        }
    }

    fn name(&self) -> String {
        format!("CARD {}", self.set + 1)
    }

    fn show(&self, shared: &Shared, change: impl FnOnce(&mut SetDto)) {
        change(&mut lock(shared).copies.cards.sets[self.set].show);
    }

    fn now(&self, shared: &Shared, text: String) {
        self.show(shared, |s| (s.state, s.now) = ("BUSY", Some(text)));
    }

    fn say(&self, shared: &Shared, ok: bool, again: bool, text: String) {
        self.show(shared, |s| s.said = Some(Said { ok, again, text }));
    }

    pub fn round(&mut self, shared: &Shared) {
        let (main, order, held) = {
            let mut g = lock(shared);
            let main = PathBuf::from(g.recorder_primary_dir());
            let held = g.copies.cards.hold;
            let order = (!held)
                .then(|| g.copies.cards.sets[self.set].order.take())
                .flatten();
            g.copies.cards.sets[self.set].reads = !held;
            (main, order, held)
        };
        if !held {
            if main != self.main {
                self.book = Book::load(&main, self.set);
                self.main = main;
                self.checked = None;
                self.problems.clear();
            }
            self.work(shared, order);
        }
        lock(shared).copies.cards.sets[self.set].reads = false;
    }

    /// The card of this set that is in. If there are several, the one used last.
    fn card_in(&self, found: &[Found]) -> Option<Found> {
        let mut cards = self.book.cards.iter().rev();
        cards.find_map(|c| found.iter().find(|f| f.volume.id == c.id).cloned())
    }

    fn work(&mut self, shared: &Shared, order: Option<Order>) {
        if let Some(Order::Use { id }) = &order {
            let found = lock(shared).copies.cards.found.clone();
            if let Some(f) = found.iter().find(|f| f.volume.id == *id) {
                self.book.take_in(id, &f.volume.label);
                self.checked = None;
                self.problems.clear();
                self.save(shared);
            }
        }
        if let Some(Order::Format { id, name, typed }) = &order {
            self.format(shared, id, name, typed);
        }
        let now = {
            let g = lock(shared);
            let rolls = g.recorder.active_files();
            let main_is_open = g.recorder.main_is_open();
            self.card_in(&g.copies.cards.found).map(|mut card| Now {
                card: {
                    // The finder looks every few seconds. Files may have been deleted since, and
                    // a card that counts as full stays so.
                    if order.is_some() {
                        let now = rr_storage::query_disk_space(&card.volume.at);
                        card.free = now.map_or(card.free, |(free, _)| free);
                    }
                    card
                },
                state: g.state.clone(),
                recording: g.is_recording(),
                folders: g.recorder.folders(),
                rolls: rolls
                    .and_then(|(main, backup, ..)| if main_is_open { Some(main) } else { backup })
                    .map(PathBuf::from),
            })
        };
        let Some(now) = now else {
            self.checked = None;
            self.was_in = None;
            self.problems.clear();
            // Linux lets go of a pulled card at once: then no write fails, the card is just gone.
            let cut = self.follows.take().is_some() | std::mem::take(&mut self.broke);
            // Asked for anything: the operator has seen it.
            self.pulled = (self.pulled || cut) && order.is_none();
            self.finish(shared, None);
            return;
        };
        if self.was_in.as_ref() != Some(&now.card.volume) {
            // Put in again, or in another place: whatever was wrong may be right now.
            if self.was_in.replace(now.card.volume.clone()).is_some() {
                self.checked = None;
            }
            self.follows = None;
            // What was said of a card that was taken out is not true of one that is in.
            if order.is_none() {
                self.show(shared, |s| s.said = None);
            }
        }
        self.pulled = false;
        self.broke &= self.checked.is_some();
        self.follow(shared, &now, order.as_ref());
        self.finish(shared, Some(&now));
    }

    fn follow(&mut self, shared: &Shared, now: &Now, order: Option<&Order>) {
        let id = now.card.volume.id.clone();
        match order {
            Some(Order::Forget) => {
                self.book.cards.retain(|c| c.id != id);
                self.save(shared);
                self.say(
                    shared,
                    true,
                    false,
                    "The app leaves this card alone now".into(),
                );
                return;
            }
            Some(Order::Eject { anyway }) => return self.eject(shared, now, *anyway),
            Some(Order::CopyAll) => {
                if let Some(card) = self.book.card(&id) {
                    (card.all, card.full) = (true, false);
                }
                self.save(shared);
            }
            Some(Order::Live { on }) => {
                self.book.live = *on;
                self.save(shared);
            }
            Some(Order::Again) => {
                self.checked = None;
                self.broke = false;
                self.problems.clear();
            }
            Some(Order::Use { .. } | Order::Format { .. } | Order::Speed | Order::FullTest)
            | None => {}
        }
        if !self.is_fit(shared, now) {
            return;
        }
        match order {
            Some(Order::Speed) => self.speed(shared, now),
            Some(Order::FullTest) => self.full_test(shared, now),
            _ => {}
        }
        if !self.copy_takes(shared, now) {
            return;
        }
        if now.recording {
            self.follow_take(shared, now);
        } else if self.write_lists(shared, now, false).is_some() {
            let all_there = now.state.takes.iter().all(|t| t.sha256.is_some());
            if all_there && self.follows.is_none() && now.card.volume.at.join(INCOMING).is_dir() {
                follow::clear(&now.card.volume.at);
            }
        }
    }

    fn save(&mut self, shared: &Shared) {
        if let Err(why) = self.book.save(&self.main, self.set) {
            let text = format!("what is on this card cannot be written down: {why}");
            self.say(shared, false, false, text);
        }
    }

    /// Everything the screen shows, after a round.
    fn finish(&self, shared: &Shared, now: Option<&Now>) {
        let mut g = lock(shared);
        let here = now.filter(|n| {
            g.copies
                .cards
                .found
                .iter()
                .any(|f| f.volume.id == n.card.volume.id)
        });
        let id = here.map(|n| n.card.volume.id.clone()).unwrap_or_default();
        let card = self.book.cards.iter().find(|c| c.id == id);
        let on_a_card = |t: &TakeDto| {
            self.book
                .cards
                .iter()
                .any(|c| c.takes.contains_key(&key(t)))
        };
        let old = |c: &Card, t: &TakeDto| {
            let there = c.takes.get(&key(t));
            there.is_some_and(|e| t.sha256.as_ref().is_some_and(|s| *s != e.sha256))
        };
        let takes = &g.state.takes;
        let waiting = if self.book.cards.is_empty() {
            0
        } else {
            takes.iter().filter(|t| !on_a_card(t)).count()
        };
        let out = |t: &&TakeDto| {
            self.book
                .cards
                .iter()
                .any(|c| c.id != id && !c.gone && old(c, t))
        };
        let outdated = takes.iter().filter(out).count();
        let on_card = card.map_or(0, |c| c.takes.len());
        let fault = match &self.checked {
            Some((_, Err(why))) => Some(why.clone()),
            _ => None,
        };
        let full = card.is_some_and(|c| c.full);
        let state = match card {
            _ if self.pulled => "FAULT",
            None => "NONE",
            Some(_) if fault.is_some() => "FAULT",
            Some(_) if full => "FULL",
            Some(_) => "READY",
        };
        let dto = here.map(|n| g.card_dto(&n.card, Some(self.set + 1)));
        let name = self.name();
        let takes_wait = match waiting {
            0 => String::new(),
            1 => ". 1 take is on no card".into(),
            n => format!(". {n} takes are on no card"),
        };
        let code = format!("CARD_{}", self.set + 1);
        let why = fault.clone().unwrap_or_default();
        let alarm = match state {
            "FAULT" if self.pulled => Some(format!(
                "{name} WAS TAKEN OUT WHILE IT WAS WRITTEN ON{takes_wait}. Put it in again"
            )),
            "FAULT" => Some(format!("{name}: {why}{takes_wait}")),
            "FULL" => Some(format!(
                "{name} IS FULL{takes_wait}. Eject it and put in the next one"
            )),
            _ => None,
        };
        match alarm {
            Some(text) => g.push_banner("WARNING", &code, &text),
            None => g.clear_banner(&code),
        }
        let show = &mut g.copies.cards.sets[self.set].show;
        *show = SetDto {
            state,
            card: dto,
            now: None,
            on_card,
            waiting,
            outdated,
            live: self.book.live,
            problems: self.problems.iter().map(|(_, p)| p.clone()).collect(),
            speed: match &self.checked {
                Some((_, Ok(speed))) if card.is_some() => Some(speed.clone()),
                _ => None,
            },
            said: show.said.take(),
        };
    }
}
