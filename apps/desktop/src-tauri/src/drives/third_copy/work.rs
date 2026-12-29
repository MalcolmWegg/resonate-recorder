//! The thread that copies to the third drive.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rr_bwf::extended_windows_path;
use rr_storage::{copy_checked, query_disk_space, StorageError};

use super::book::{self, Book};
use super::{may_use, Order, Place, ThirdDto, BANNER_THIRD};
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::TakeDto;
use crate::drives::cards::{job_for, key, on, pace, words, Failed, Job, Said, INCOMING, SPARE};
use crate::drives::roll_delivery::{can_eject, let_go, mount_of, KnownFiles};
use crate::system::app_settings;
use crate::system::stay_alive::lock;

type Shared = Arc<Mutex<DesktopEngine>>;

/// All files are looked at this often, takes every second.
const FILES_EVERY: Duration = Duration::from_secs(5);
/// After a fault. A network needs a while to come back.
const AGAIN_AFTER: Duration = Duration::from_secs(10);
const GB: f64 = 1024.0 * 1024.0 * 1024.0;

#[derive(Default)]
pub struct Worker {
    /// The recording folder `book` belongs to.
    main: PathBuf,
    book: Book,
    known: KnownFiles,
    /// The folder with the copy, once it has been found and compared with the book.
    at: Option<PathBuf>,
    /// Trouble with single files, by take or path.
    problems: Vec<(String, String)>,
    /// `AWAY`, `FULL` or `FAULT`, why, and since when.
    fault: Option<(&'static str, String, Instant)>,
    files_seen: Option<Instant>,
    same_drive: bool,
    /// The operator had it ejected: no alarm until it was there again.
    ejected: bool,
}

struct Now {
    takes: Vec<TakeDto>,
    folders: Vec<PathBuf>,
    /// A take rolls, or a slow drive still writes one.
    busy: bool,
    /// Files that the tape or a take is writing.
    tape: Option<PathBuf>,
}

impl Worker {
    pub fn round(&mut self, shared: &Shared) {
        let (main, order, held, place) = {
            let mut g = lock(shared);
            let held = g.copies.cards.hold;
            let order = (!held).then(|| g.copies.third.order.take()).flatten();
            g.copies.third.reads =
                !held && !(g.copies.third.place.dir.is_empty() && order.is_none());
            let main = PathBuf::from(g.recorder_primary_dir());
            (main, order, held, g.copies.third.place.clone())
        };
        if !held {
            if main != self.main {
                *self = Self {
                    book: Book::load(&main),
                    main,
                    ..Self::default()
                };
            }
            self.work(shared, order, place);
        }
        lock(shared).copies.third.reads = false;
    }

    fn say(&self, shared: &Shared, ok: bool, text: impl Into<String>) {
        let (again, text) = (false, text.into());
        lock(shared).copies.third.show.said = Some(Said { ok, again, text });
    }

    fn tell(&self, shared: &Shared, now: String) {
        let show = &mut lock(shared).copies.third.show;
        (show.state, show.now) = ("BUSY", Some(now));
    }

    fn start_over(&mut self) {
        (self.at, self.fault, self.files_seen) = (None, None, None);
        self.problems.clear();
        self.ejected = false;
    }

    fn work(&mut self, shared: &Shared, order: Option<Order>, mut place: Place) {
        let now = {
            let g = lock(shared);
            let tape = &g.always_record.config;
            Now {
                takes: g.state.takes.clone(),
                folders: g.recorder.folders(),
                busy: g.is_recording() || g.recorder.must_stay_open(),
                tape: tape.enabled.then(|| PathBuf::from(tape.target_dir.trim())),
            }
        };
        match &order {
            Some(Order::Use { dir }) => match self.use_place(shared, dir.trim(), &now) {
                Ok(new) => place = new,
                Err(why) => {
                    let text = format!("this folder cannot be used: {why}");
                    self.say(shared, false, text);
                }
            },
            Some(Order::Off) => {
                place = Place::default();
                self.start_over();
                if let Err(why) = keep(shared, &place) {
                    self.say(shared, false, why);
                }
            }
            Some(Order::Again) => {
                self.start_over();
                // Compared with what is really there.
                self.known = KnownFiles::default();
            }
            Some(Order::Eject) | None => {}
        }
        if place.dir.is_empty() {
            let mut g = lock(shared);
            let said = g.copies.third.show.said.take();
            g.copies.third.show = ThirdDto {
                state: "OFF",
                said,
                ..ThirdDto::default()
            };
            return g.clear_banner(BANNER_THIRD);
        }
        let dir = PathBuf::from(&place.dir);
        let rest = |(_, _, at): &(_, _, Instant)| at.elapsed() < AGAIN_AFTER;
        if order.is_some() || !self.fault.as_ref().is_some_and(rest) {
            match self.copy(shared, &dir, &place, &now) {
                Ok(done) => {
                    self.fault = None;
                    self.ejected = false;
                    if order == Some(Order::Eject) {
                        self.eject(shared, &dir, done);
                    }
                }
                Err((state, why)) => {
                    if order == Some(Order::Eject) {
                        self.say(shared, false, why.clone());
                    }
                    self.fault = Some((state, why, Instant::now()));
                    // Looked at anew when it is back: another one may be there then.
                    self.at = None;
                }
            }
        }
        self.finish(shared, &dir);
    }

    fn use_place(&mut self, shared: &Shared, dir: &str, now: &Now) -> Result<Place, String> {
        let path = Path::new(dir);
        may_use(path, &now.folders)?;
        let id = book::begin_place(path)?;
        // Now that it is there, a link to one of the folders shows.
        may_use(path, &now.folders)?;
        let place = Place {
            dir: dir.to_owned(),
            id,
        };
        keep(shared, &place)?;
        self.start_over();
        Ok(place)
    }

    /// Bring the copy up to date. `Ok(false)` = something more important came up.
    fn copy(
        &mut self,
        shared: &Shared,
        dir: &Path,
        place: &Place,
        now: &Now,
    ) -> Result<bool, (&'static str, String)> {
        let away = || ("AWAY", "it is not connected".to_owned());
        if !book::is_place(dir, &place.id) {
            return Err(away());
        }
        may_use(dir, &now.folders).map_err(|why| ("FAULT", why))?;
        // The main drive is gone and says so itself.
        if fs::metadata(&self.main).is_err() {
            return Ok(false);
        }
        let at = match &self.at {
            Some(at) => at.clone(),
            None => self.look_at(dir, place, now)?,
        };
        let done = self.copy_takes(shared, &at, now);
        let done = match done {
            Ok(true) if !now.busy => self.copy_files(shared, &at, now),
            done => done,
        };
        done.map_err(|why| match why {
            // Did the drive go away meanwhile?
            _ if !book::is_place(dir, &place.id) => away(),
            Failed::Full => ("FULL", "there is no room on it".to_owned()),
            Failed::Card(why) | Failed::Take(why) => ("FAULT", of_a_drive(&why)),
            Failed::Stopped => ("FAULT", "it was interrupted".to_owned()),
        })
    }

    /// The folder with the copy. What is not in it any more is copied again.
    fn look_at(
        &mut self,
        dir: &Path,
        place: &Place,
        now: &Now,
    ) -> Result<PathBuf, (&'static str, String)> {
        let fault = |why: String| ("FAULT", why);
        if self.book.place != place.id {
            self.book.takes.clear();
            self.book.files.clear();
            self.book.place.clone_from(&place.id);
        }
        // First the book, or the next start would not know the folder it makes.
        self.book.save(&self.main).map_err(fault)?;
        let at = self.book.folder(dir, &self.main).map_err(fault)?;
        let there = |file: &str| on(&at, file).metadata().ok().map(|m| m.len());
        self.book.takes.retain(|_, e| there(&e.file).is_some());
        self.book.files.retain(|f, (len, _)| there(f) == Some(*len));
        for t in &now.takes {
            // What it left there under an older name is cleared away with its next copy.
            let Some(job) = job_for(t, &now.folders) else {
                continue;
            };
            if self.book.takes.get(&key(t)) == Some(&job.want)
                && there(&job.want.file) != Some(job.size)
            {
                self.book.takes.remove(&key(t));
            }
        }
        let mount = mount_of(&at);
        self.same_drive = mount.is_some() && now.folders.iter().any(|f| mount_of(f) == mount);
        self.at = Some(at.clone());
        Ok(at)
    }

    /// Oldest first.
    fn due(&self, now: &Now) -> Vec<(TakeDto, Job)> {
        let jobs = now.takes.iter().rev();
        let jobs = jobs.filter_map(|t| Some((t, job_for(t, &now.folders)?)));
        jobs.filter(|(t, j)| self.book.takes.get(&key(t)) != Some(&j.want))
            .map(|(t, j)| (t.clone(), j))
            .collect()
    }

    fn save(&mut self) -> Result<(), Failed> {
        let saved = self.book.save(&self.main);
        // Without it everything is compared again after the next start, and nothing is lost.
        saved.map_err(|e| Failed::Take(format!("the list of what is on it: {e}")))
    }

    fn copy_takes(&mut self, shared: &Shared, at: &Path, now: &Now) -> Result<bool, Failed> {
        let due = self.due(now);
        let open = |id: &String| due.iter().any(|(t, _)| t.id == *id) || id.contains('/');
        self.problems.retain(|(id, _)| open(id));
        let count = due.len();
        for (n, (take, job)) in due.into_iter().enumerate() {
            if self.problems.iter().any(|(id, _)| *id == take.id) {
                continue;
            }
            let name = &take.filename;
            self.tell(shared, format!("Copying {name} ({} of {count})", n + 1));
            let free = query_disk_space(at).map_or(u64::MAX, |(free, _)| free);
            if job.size.saturating_add(SPARE) > free && !on(at, &job.want.file).is_file() {
                return Err(Failed::Full);
            }
            let was = self.book.takes.get(&key(&take)).cloned();
            match job.run(at, was.as_ref(), &mut self.known, &mut go_on(shared)) {
                Ok(_) => {
                    self.book.takes.insert(key(&take), job.want);
                    self.save()?;
                }
                Err(Failed::Stopped) => return Ok(false),
                Err(Failed::Take(why)) => {
                    // Changed while it was copied: the next round sees it as it is then.
                    let same = |t: &TakeDto| t.id == take.id && t.sha256 == take.sha256;
                    if lock(shared).state.takes.iter().any(same) {
                        let why = format!("{name}: {}", of_a_drive(&why));
                        self.problems.push((take.id, why));
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Ok(true)
    }

    /// Everything that is no take: reports, checksum lists, the take list, sides.
    fn copy_files(&mut self, shared: &Shared, at: &Path, now: &Now) -> Result<bool, Failed> {
        if self.files_seen.is_some_and(|t| t.elapsed() < FILES_EVERY) {
            return Ok(true);
        }
        let mut go_on = go_on(shared);
        // Files of takes come with their takes, checked against what was recorded.
        let below = |f: &str| {
            let rest = Path::new(f).strip_prefix(&self.main).ok()?;
            let names = rest.components().map(|c| c.as_os_str().to_string_lossy());
            Some(names.collect::<Vec<_>>().join("/"))
        };
        let of_takes = now.takes.iter().filter_map(|t| t.file_path.as_deref());
        let of_takes: HashSet<String> = of_takes.filter_map(below).collect();
        let there = book::files_in(&self.main);
        let there = there.map_err(|e| Failed::Take(format!("the main drive: {e}")))?;
        let tape = |f: &str| (now.tape.as_ref()).is_some_and(|t| on(&self.main, f).starts_with(t));
        let mut problems = Vec::new();
        let mut changed = false;
        for (file, stamp) in there {
            if of_takes.contains(&file) || self.book.files.get(&file) == Some(&stamp) || tape(&file)
            {
                continue;
            }
            // Nobody waits for them while a take rolls.
            if !go_on() || lock(shared).is_recording() {
                return self.after_files(changed, false);
            }
            let from = on(&self.main, &file);
            match bring(&from, at, &file, &mut go_on) {
                // Written while it was copied: once more the next time.
                Ok(()) if book::stamp(&from) != Some(stamp) => {}
                Ok(()) => {
                    self.book.files.insert(file, stamp);
                    changed = true;
                }
                Err(StorageError::Stopped) => return self.after_files(changed, false),
                Err(StorageError::Io(e)) if e.kind() == std::io::ErrorKind::StorageFull => {
                    return Err(Failed::Full)
                }
                Err(_) if !from.is_file() => {}
                // One that the main drive cannot read must not keep the others back.
                Err(e) if fs::File::open(&from).is_err() => {
                    problems.push((format!("/{file}"), format!("{file}: {e}")));
                }
                Err(StorageError::Io(e)) => return Err(Failed::Card(words(&e))),
                Err(e) => return Err(Failed::Card(e.to_string())),
            }
        }
        self.problems.retain(|(id, _)| !id.starts_with('/'));
        self.problems.extend(problems);
        self.files_seen = Some(Instant::now());
        self.after_files(changed, true)
    }

    fn after_files(&mut self, changed: bool, done: bool) -> Result<bool, Failed> {
        if changed {
            self.save()?;
        }
        Ok(done)
    }

    fn eject(&mut self, shared: &Shared, dir: &Path, done: bool) {
        if !done {
            return self.say(
                shared,
                false,
                "it was interrupted. Try again after the take",
            );
        }
        if let Some((_, why)) = self.problems.first() {
            return self.say(shared, false, format!("not everything is on it. {why}"));
        }
        self.tell(shared, "Letting go of the drive".into());
        let gone = can_eject(dir).and_then(|()| {
            let mount = mount_of(dir).ok_or("it is not a drive that can be taken out")?;
            let_go(&mount)
        });
        match gone {
            Err(why) => self.say(shared, false, why),
            Ok(()) => {
                self.ejected = true;
                self.at = None;
                self.fault = Some(("AWAY", "it was ejected".into(), Instant::now()));
                self.say(shared, true, "The third drive can be taken out");
            }
        }
    }

    /// Everything the screen shows, after a round.
    fn finish(&self, shared: &Shared, dir: &Path) {
        let room = self.at.as_ref().and_then(|at| query_disk_space(at).ok());
        let mut g = lock(shared);
        let on_it = |t: &&TakeDto| match (self.book.takes.get(&key(t)), &t.sha256) {
            (Some(e), Some(sha)) => e.sha256 == *sha,
            _ => false,
        };
        let takes = &g.state.takes;
        let there = takes.iter().filter(on_it).count();
        let waiting = takes.len() - there;
        let wait = match waiting {
            0 => String::new(),
            1 => ". 1 take is not on it".into(),
            n => format!(". {n} takes are not on it"),
        };
        let (state, alarm) = match &self.fault {
            None if self.problems.is_empty() => ("READY", None),
            None => {
                let why = self.problems[0].1.clone();
                ("READY", Some(format!("THIRD DRIVE: {why}")))
            }
            Some(("AWAY", ..)) if self.ejected => ("AWAY", None),
            Some(("AWAY", ..)) => ("AWAY", Some(format!("THIRD DRIVE IS NOT THERE{wait}"))),
            Some(("FULL", ..)) => ("FULL", Some(format!("THIRD DRIVE IS FULL{wait}"))),
            Some((state, why, _)) => (*state, Some(format!("THIRD DRIVE: {why}{wait}"))),
        };
        match alarm {
            Some(text) => g.push_banner("WARNING", BANNER_THIRD, &text),
            None => g.clear_banner(BANNER_THIRD),
        }
        let gb = |bytes: u64| (bytes as f64 / GB * 10.0).round() / 10.0;
        let (free, total) = room.unwrap_or_default();
        let show = &mut g.copies.third.show;
        *show = ThirdDto {
            state,
            dir: dir.display().to_string(),
            at: (self.at.as_ref()).map_or_else(String::new, |at| at.display().to_string()),
            free_gb: gb(free),
            total_gb: gb(total),
            on_it: there,
            waiting,
            now: None,
            problems: self.problems.iter().map(|(_, p)| p.clone()).collect(),
            same_drive: self.same_drive,
            said: show.said.take(),
        };
    }
}

/// An order for the third drive interrupts, and so does the ejecting of the main drive.
fn go_on(shared: &Shared) -> impl FnMut() -> bool + '_ {
    pace(shared, |g| g.copies.third.order.is_some())
}

/// Copied beside its place and read back before it takes it.
fn bring(
    from: &Path,
    root: &Path,
    file: &str,
    go_on: &mut dyn FnMut() -> bool,
) -> Result<(), StorageError> {
    let to = on(root, file);
    let incoming = root.join(INCOMING);
    let tmp = incoming.join(to.file_name().unwrap_or_default());
    let _ = fs::remove_file(&tmp);
    copy_checked(from, &tmp, root, None, go_on)?;
    if let Some(dir) = to.parent() {
        fs::create_dir_all(extended_windows_path(dir))?;
    }
    fs::rename(extended_windows_path(&tmp), extended_windows_path(&to))?;
    let _ = fs::remove_dir(&incoming);
    Ok(())
}

/// The words for a card do not fit all drives.
fn of_a_drive(why: &str) -> String {
    why.replace(" Is the lock on its side closed?", "")
        .replace("Do not use this card", "Do not use this drive")
        .replace("on this card", "on the third drive")
}

fn keep(shared: &Shared, place: &Place) -> Result<(), String> {
    lock(shared).copies.third.place = place.clone();
    // The tests must not touch the settings of this computer.
    if !cfg!(test) {
        app_settings::update(|s| s.third = place.clone())?;
    }
    Ok(())
}
