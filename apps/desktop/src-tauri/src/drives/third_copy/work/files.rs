//! The lists, reports and small files beside the takes, and eject.

use super::super::book::{self};
use super::super::{ThirdDto, BANNER_THIRD};
use super::{bring, go_on, Now, Shared, Worker, GB};
use crate::cart::types::TakeDto;
use crate::drives::cards::{key, on, words, Failed};
use crate::drives::roll_delivery::{can_eject, let_go, mount_of};
use crate::system::stay_alive::lock;
use rr_storage::{query_disk_space, StorageError};
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

/// All files are looked at this often, takes every second.
pub(super) const FILES_EVERY: Duration = Duration::from_secs(5);

impl Worker {
    /// Everything that is no take: reports, checksum lists, the take list, sides.
    pub(super) fn copy_files(
        &mut self,
        shared: &Shared,
        at: &Path,
        now: &Now,
    ) -> Result<bool, Failed> {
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

    pub(super) fn after_files(&mut self, changed: bool, done: bool) -> Result<bool, Failed> {
        if changed {
            self.save()?;
        }
        Ok(done)
    }

    pub(super) fn eject(&mut self, shared: &Shared, dir: &Path, done: bool) {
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
    pub(super) fn finish(&self, shared: &Shared, dir: &Path) {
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
