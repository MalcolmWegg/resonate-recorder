//! The thread of one set of cards.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::book::{key, Book, Card};
use super::care;
use super::check::{check, words, Speed, QUICK_MB};
use super::copy::{job_for, on, Failed, Job, INCOMING};
use super::follow::{self, Follower};
use super::{Found, Order, Said, SetDto, Volume};
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::{FullStateDto, TakeDto};
use crate::drives::drive_space::BANNER_DRIVE_SLOW;
use crate::drives::roll_delivery::{has_lists, let_go, stamp_of, write_on_card, KnownFiles};
use crate::system::stay_alive::lock;

type Shared = Arc<Mutex<DesktopEngine>>;

const SPEED_MB: usize = 256;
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

    /// Bring over what the take that rolls has got since the last round.
    fn follow_take(&mut self, shared: &Shared, now: &Now) {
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
    fn is_fit(&mut self, shared: &Shared, now: &Now) -> bool {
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
    fn due<'a>(&self, now: &'a Now) -> Vec<(&'a TakeDto, Job)> {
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
    fn copy_takes(&mut self, shared: &Shared, now: &Now) -> bool {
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
    fn end_of_follow(&mut self, shared: &Shared, job: &Job, free: u64) -> u64 {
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
    fn write_lists(&mut self, shared: &Shared, now: &Now, all: bool) -> Option<Vec<String>> {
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

    fn format(&mut self, shared: &Shared, id: &str, name: &str, typed: &str) {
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
        let new = super::find(&used).into_iter().find(|f| {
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

    fn speed(&mut self, shared: &Shared, now: &Now) {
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

    fn full_test(&mut self, shared: &Shared, now: &Now) {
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

    fn eject(&mut self, shared: &Shared, now: &Now, anyway: bool) {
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

/// Is the take still called what it is called on the card?
fn on_same_path(take: &TakeDto, file: &str) -> bool {
    let path = take.file_path.as_deref().unwrap_or_default();
    let end = Path::new(file);
    Path::new(path).ends_with(end)
}

fn rolls(state: &FullStateDto, card: &Card) -> Vec<String> {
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
