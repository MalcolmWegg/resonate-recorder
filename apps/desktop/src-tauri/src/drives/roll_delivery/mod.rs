//! What is owed to the drives between takes: the copies a drive missed while it was away, and
//! for a closed roll the reports and checksum lists beside its takes, on every drive.
//!
//! All of it runs on one thread of its own, never holds the engine while a drive works, and
//! steps aside as soon as a take rolls.

use std::collections::{BTreeMap, HashSet};
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::{BannerDto, TakeDto};
use crate::system::stay_alive::{caught, keep_doing, lock};
use crate::takes::take_verify::file_turn;

mod copies;
pub mod eject;
mod lists;
pub mod pack;
pub mod placed;
mod platform;
pub use lists::{has_lists, stamp_of, write_on_card, Known as KnownFiles};
pub use platform::{can_eject, eject as let_go, format_card, mount_of, mounted, volume_of, Volume};
#[cfg(test)]
mod roll_delivery_tests;
pub mod view;

use copies::Failed;
use lists::Known;

/// The drive that was away has everything again, or why not.
pub const BANNER_CATCH_UP: &str = "CATCH_UP";
/// The closed roll has its reports and checksums, or why not.
pub const BANNER_ROLL: &str = "ROLL_LISTS";
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// How often a running job asks whether a take has begun.
const ASK_EVERY: Duration = Duration::from_millis(50);

/// What is still to be done.
#[derive(Debug, Default)]
pub struct Owed {
    /// `true`: closed by the operator. `false`: something changed, bring its lists up to date
    /// if it has any.
    rolls: BTreeMap<String, bool>,
    /// Takes that could not be copied. Not tried again until a drive comes back.
    gave_up: HashSet<String>,
    /// The drives that answered last time.
    there: Vec<PathBuf>,
    /// Taken off the computer by the operator.
    ejected: eject::Ejected,
    /// Only who holds this works on the files.
    known: Arc<Mutex<Known>>,
    /// What is being done at this moment, for the screen.
    now: Option<String>,
}

impl DesktopEngine {
    /// The operator went on to another roll.
    pub(crate) fn roll_closed(&mut self, roll: &str) {
        if self.state.takes.iter().any(|t| t.roll == roll) {
            self.copies.owed.rolls.insert(roll.to_owned(), true);
        }
    }

    /// A file of this roll is not what it was.
    pub(crate) fn roll_changed(&mut self, roll: &str) {
        self.copies
            .owed
            .rolls
            .entry(roll.to_owned())
            .or_insert(false);
    }

    /// A take rolls, or a slow drive is still writing the end of one.
    fn is_busy(&self) -> bool {
        self.is_recording() || self.recorder.must_stay_open()
    }

    /// The good news of the last roll is old when the next take rolls. A warning stays.
    pub(crate) fn forget_roll_news(&mut self) {
        let news = |b: &BannerDto| {
            b.severity == "INFO" && [BANNER_ROLL, BANNER_CATCH_UP].contains(&b.code.as_str())
        };
        self.state.banners.retain(|b| !news(b));
    }

    /// The recording folders that answer, main first.
    fn folders_there(&mut self) -> Vec<PathBuf> {
        let rooms = self.recorder.rooms();
        let there = rooms.into_iter().filter(|(_, room)| room.is_some());
        there.map(|(folder, _)| folder).collect()
    }
}

pub fn watch(shared: Arc<Mutex<DesktopEngine>>) {
    keep_doing("roll-delivery", shared, |shared| {
        std::thread::sleep(LOOK_EVERY);
        let known = Arc::clone(&lock(shared).copies.owed.known);
        work(shared, &mut whole(&known));
        ControlFlow::Continue(())
    });
}

/// After a fault nothing counts as known any more: every file is read again.
fn whole(known: &Mutex<Known>) -> MutexGuard<'_, Known> {
    known.lock().unwrap_or_else(|poisoned| {
        known.clear_poison();
        let mut known = poisoned.into_inner();
        *known = Known::default();
        known
    })
}

fn say(shared: &Arc<Mutex<DesktopEngine>>, now: Option<String>) {
    lock(shared).copies.owed.now = now;
}

/// One look at what is owed. Everything that can be done now is done.
fn work(shared: &Arc<Mutex<DesktopEngine>>, known: &mut Known) {
    do_what_is_owed(shared, known);
    say(shared, None);
}

fn do_what_is_owed(shared: &Arc<Mutex<DesktopEngine>>, known: &mut Known) {
    copy_what_was_missed(shared, known);
    while let Some((roll, asked)) = next_roll(shared) {
        let Some(done) = caught(|| close_roll(shared, known, &roll, asked)) else {
            // Not again and again, but not without a word.
            let text = format!("ROLL {roll}: its lists failed inside the app");
            let mut g = lock(shared);
            g.push_banner("WARNING", BANNER_ROLL, &text);
            g.bump_state_rev();
            continue;
        };
        if done.is_none() {
            // A take began. The rest of it later.
            let mut g = lock(shared);
            let again = g.copies.owed.rolls.entry(roll).or_insert(false);
            *again |= asked;
            return;
        }
    }
}

fn next_roll(shared: &Arc<Mutex<DesktopEngine>>) -> Option<(String, bool)> {
    let mut g = lock(shared);
    if g.is_busy() {
        return None;
    }
    g.copies.owed.rolls.pop_first()
}

/// False as soon as a take rolls.
fn no_take_rolls(shared: &Arc<Mutex<DesktopEngine>>) -> impl FnMut() -> bool + '_ {
    let mut asked: Option<Instant> = None;
    move || {
        if asked.is_some_and(|at| at.elapsed() < ASK_EVERY) {
            return true;
        }
        asked = Some(Instant::now());
        !lock(shared).is_recording()
    }
}

/// Takes the backup drive (or the main one) missed while it was away.
fn copy_what_was_missed(shared: &Arc<Mutex<DesktopEngine>>, known: &mut Known) {
    let mut g = lock(shared);
    if g.is_busy() {
        return;
    }
    let there = g.folders_there();
    if there != g.copies.owed.there {
        let more = there.len() >= g.copies.owed.there.len();
        g.copies.owed.there.clone_from(&there);
        g.copies.owed.gave_up.clear();
        g.find_backup_copies();
        // Edits from while a drive was away or from before the start come first, or the copies
        // would differ.
        let owed = g.state.takes.iter().any(|t| t.edit_owed);
        if owed && more {
            drop(g);
            crate::takes::take_verify::finish_edits(Arc::clone(shared));
            return;
        }
    }
    let missed: Vec<TakeDto> = (g.state.takes.iter().rev())
        .filter(|t| t.mirror_verified == Some(false) && !g.copies.owed.gave_up.contains(&t.id))
        .cloned()
        .collect();
    drop(g);
    if there.len() < 2 || missed.is_empty() {
        return;
    }
    let (mut done, mut failed) = (0, Vec::new());
    for take in missed {
        match copy_take(shared, known, &take.id, &there, false) {
            Ok(true) => done += 1,
            Ok(false) => {}
            Err(Failed::Stopped) => break,
            Err(Failed::Because(why)) => {
                lock(shared).copies.owed.gave_up.insert(take.id.clone());
                failed.push(format!("{}: {why}", take.filename));
            }
        }
    }
    let mut g = lock(shared);
    let takes = |n: usize| format!("{n} take{}", if n == 1 { "" } else { "s" });
    if !failed.is_empty() {
        let (n, why) = (takes(failed.len()), failed.join("; "));
        let text = format!("CATCH-UP: {n} could not be copied to the other drive ({why})");
        g.push_banner("WARNING", BANNER_CATCH_UP, &text);
    } else if done > 0 {
        let text = format!("CATCH-UP: {} copied and read back", takes(done));
        g.push_banner("INFO", BANNER_CATCH_UP, &text);
    } else {
        return;
    }
    g.bump_state_rev();
}

/// Bring one take to the drive that lacks it, and write that down. `Ok(false)` = nothing to do.
/// One that fails badly does not keep the others from being copied.
fn copy_take(
    shared: &Arc<Mutex<DesktopEngine>>,
    known: &mut Known,
    take_id: &str,
    there: &[PathBuf],
    asked: bool,
) -> Result<bool, Failed> {
    caught(|| copy_now(shared, known, take_id, there, asked))
        .unwrap_or_else(|| Err(Failed::Because("it failed inside the app".to_owned())))
}

fn copy_now(
    shared: &Arc<Mutex<DesktopEngine>>,
    known: &mut Known,
    take_id: &str,
    there: &[PathBuf],
    asked: bool,
) -> Result<bool, Failed> {
    let _turn = file_turn();
    let find = |g: &DesktopEngine| g.state.takes.iter().find(|t| t.id == take_id).cloned();
    // As it is now: an edit may have come first.
    let Some(take) = find(&lock(shared)) else {
        return Ok(false);
    };
    let Some(job) = copies::job_for(&take, there) else {
        return Ok(false);
    };
    say(shared, Some(format!("Copying {}", take.filename)));
    let copied = job.run(asked, known, &mut no_take_rolls(shared))?;
    let mut g = lock(shared);
    let main_dir = PathBuf::from(g.recorder_primary_dir());
    let same = |t: &&mut TakeDto| t.id == take.id && t.file_path == take.file_path;
    let Some(t) = g.state.takes.iter_mut().find(same) else {
        return Ok(false);
    };
    job.note(t, &main_dir, &copied);
    let (snapshot, state) = (t.clone(), g.state.clone());
    crate::takes::persistence_bridge::persist_take_and_manifest(&snapshot, &state, &main_dir);
    g.roll_changed(&take.roll);
    g.bump_state_rev();
    Ok(true)
}

/// Copies, reports, checksums. Returns what went wrong; `None` = a take began before it was done.
fn close_roll(
    shared: &Arc<Mutex<DesktopEngine>>,
    known: &mut Known,
    roll: &str,
    asked: bool,
) -> Option<Vec<String>> {
    let mut g = lock(shared);
    let there = g.folders_there();
    let ids: Vec<String> = (g.state.takes.iter())
        .filter(|t| t.roll == roll && t.mirror_verified != Some(true))
        .map(|t| t.id.clone())
        .collect();
    drop(g);
    if !asked && !lists::has_lists(&there, roll) {
        return Some(Vec::new());
    }
    let mut problems = Vec::new();
    for id in ids.iter().filter(|_| asked && there.len() > 1) {
        match copy_take(shared, known, id, &there, true) {
            Err(Failed::Stopped) => return None,
            Err(Failed::Because(why)) => problems.push(why),
            Ok(_) => {}
        }
    }
    let turn = file_turn();
    let mut g = lock(shared);
    // What has changed up to here gets into the lists. Whatever changes from now on asks again.
    g.copies.owed.rolls.remove(roll);
    let state = g.state.clone();
    drop(g);
    let mut go_on = no_take_rolls(shared);
    let tell = |now: String| say(shared, Some(now));
    let result = lists::write(&state, roll, &there, known, &tell, &mut go_on)?;
    drop(turn);
    problems.extend(result.problems);
    let mut g = lock(shared);
    let trouble = format!("ROLL {roll}: ");
    if !problems.is_empty() {
        let text = format!("{trouble}{}", problems.join(". "));
        g.push_banner("WARNING", BANNER_ROLL, &text);
    } else if asked {
        let on = if result.drives == 1 {
            "the drive"
        } else {
            "both drives"
        };
        let text = format!(
            "ROLL {roll} IS CLOSED: {} files read back, reports and checksums are on {on}",
            result.files
        );
        g.push_banner("INFO", BANNER_ROLL, &text);
    } else {
        // It was about a file that has been put right or deleted since.
        let old = |b: &BannerDto| b.code == BANNER_ROLL && b.message.starts_with(&trouble);
        g.state.banners.retain(|b| !old(b));
    }
    g.bump_state_rev();
    Some(problems)
}
