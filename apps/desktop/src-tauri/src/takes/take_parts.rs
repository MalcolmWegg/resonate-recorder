//! A take in several files: a drive failed while it rolled and the take went on in a further
//! file (`drive_writer/parts.rs`). Every part is an entry of its own in the take list, so that
//! nothing recorded is out of sight. This is where parts get their names, and are found again.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rr_bwf::read_metadata;
use rr_bwf::reader::read_metadata_for_recovery;

use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::TakeDto;
use crate::takes::drive_writer::{DriveStatus, Part};
use crate::takes::take_journal::{join_notes, recovery_options, repair};
use crate::timecode::tc_clock::{format_duration_hms, parse_frame_rate, samples_to_tc_str};

const MARK: &str = "_PART";
/// A copy in one piece is taken before one in parts, even if a crash cut it this much shorter.
const AS_LONG_SECS: u64 = 2;

/// Name of part `n` of a take. `again` = how many names were taken already.
pub fn further_name(stem: &str, n: usize, again: u32) -> String {
    match again {
        0 => format!("{stem}{MARK}{n}.WAV"),
        a => format!("{stem}{MARK}{n}_{a:02}.WAV"),
    }
}

/// The name of the first file, without the ending, if this is one of the further ones.
pub fn first_stem(file: &str) -> Option<&str> {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    let (first, n) = stem.rsplit_once(MARK)?;
    let mut n = n.splitn(2, '_');
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (n.next().is_some_and(number) && n.next().is_none_or(number)).then_some(first)
}

/// The ID inside part `n`, which begins with frame `first` of the take: tells whose part it is.
pub fn further_uid(uid: &str, n: usize, first: u64) -> String {
    format!("{uid}-PART{n}-{first}")
}

/// The ID inside a file, even if that was never closed.
pub fn uid_in(file: &Path) -> Option<String> {
    let meta = read_metadata(file).or_else(|_| read_metadata_for_recovery(file));
    meta.ok()?.ixml.map(|x| x.file_uid)
}

/// `(n, first frame)`, if this is the ID of a further part of the take `uid`.
fn read_uid(it: &str, uid: &str) -> Option<(usize, u64)> {
    let (n, first) = it
        .strip_prefix(uid)?
        .strip_prefix("-PART")?
        .split_once('-')?;
    Some((n.parse().ok()?, first.parse().ok()?))
}

/// The further parts of a take beside its first file, in their order.
pub fn find_further(first: &Path, uid: &str) -> Vec<Part> {
    let stem = first.file_stem().unwrap_or_default().to_string_lossy();
    let Some(files) = first.parent().and_then(|d| std::fs::read_dir(d).ok()) else {
        return Vec::new();
    };
    let mut found: Vec<(usize, Part)> = files
        .flatten()
        .filter(|f| first_stem(&f.file_name().to_string_lossy()) == Some(&*stem))
        .filter_map(|f| {
            let (n, first) = read_uid(&uid_in(&f.path())?, uid)?;
            let part = Part {
                path: f.path(),
                first,
                frames: 0,
                whole: false,
            };
            Some((n, part))
        })
        .collect();
    found.sort_by_key(|(n, _)| *n);
    found.into_iter().map(|(_, p)| p).collect()
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

pub fn names(parts: &[Part]) -> String {
    let all: Vec<String> = parts.iter().map(|p| name_of(&p.path)).collect();
    all.join(", ")
}

/// How far the sound in `parts` goes.
pub fn length(parts: &[Part]) -> u64 {
    parts.iter().map(|p| p.first + p.frames).max().unwrap_or(0)
}

/// `PART 2 of 3`, and how much of its end the next one has too.
fn label(parts: &[Part], i: usize, rate: u32) -> String {
    let mut text = format!("PART {} of {}", i + 1, parts.len());
    if let (Some(p), Some(next)) = (parts.get(i), parts.get(i + 1)) {
        let twice = (p.first + p.frames).saturating_sub(next.first) as f64 / f64::from(rate);
        if twice >= 0.05 {
            text += &format!(" (its last {twice:.1} s are in part {} too)", i + 2);
        }
    }
    text
}

/// Put the label first, in place of an older one.
fn relabel(notes: &str, label: &str) -> String {
    let (old, rest) = notes.split_once("; ").unwrap_or((notes, ""));
    let is_label = |s: &str| {
        let words: Vec<&str> = s.splitn(5, ' ').collect();
        let number = |i: usize| words.get(i).is_some_and(|w| w.parse::<u8>().is_ok());
        words.first() == Some(&"PART") && words.get(2) == Some(&"of") && number(1) && number(3)
    };
    let rest = if is_label(old) { rest } else { notes };
    join_notes(label, rest.trim())
        .trim_end_matches("; ")
        .to_owned()
}

/// The entries for `parts` of one take, first part first. `start` = time of its first frame.
/// Their IDs are still to be given.
pub fn entries(take: &TakeDto, parts: &[Part], start: u64, fps: &str) -> Vec<TakeDto> {
    let rate = take.sample_rate.unwrap_or(48_000).max(1);
    let one = |(i, p): (usize, &Part)| {
        let secs = p.frames as f64 / f64::from(rate);
        TakeDto {
            filename: name_of(&p.path),
            file_path: Some(p.path.display().to_string()),
            backup_path: None,
            tc_start: samples_to_tc_str(start + p.first, parse_frame_rate(fps), rate),
            duration_secs: secs,
            duration_tc: format_duration_hms(secs),
            verified: p.whole,
            notes: relabel(&take.notes, &label(parts, i, rate)),
            ..take.clone()
        }
    };
    parts.iter().enumerate().map(one).collect()
}

/// What a take that was cut off has on one drive, repaired.
fn repaired(first: Option<&str>, uid: &str) -> Vec<Part> {
    let Some(first) = first.map(PathBuf::from) else {
        return Vec::new();
    };
    let further = find_further(&first, uid);
    let one = Part {
        path: first,
        first: 0,
        frames: 0,
        whole: false,
    };
    let mut all: Vec<Part> = std::iter::once(one).chain(further).collect();
    if all.len() < 2 {
        return all; // The ordinary repair does it.
    }
    let opts = recovery_options();
    all.retain_mut(|p| match repair(&p.path, &opts, false) {
        Ok((frames, _)) => {
            (p.frames, p.whole) = (frames, true);
            true
        }
        Err(_) => false,
    });
    all
}

/// What to do with a take that was cut off.
pub enum CutOff {
    /// One file, as usual. The take says which.
    OneFile,
    Parts(Vec<Part>),
}

/// Look for further parts of a take that was cut off, and choose the drive that has the most.
pub fn after_a_crash(take: &mut TakeDto, uid: &str) -> CutOff {
    let of_first = |p: &Option<String>| uid_in(Path::new(p.as_deref()?));
    let uid = match uid {
        "" => of_first(&take.file_path).or_else(|| of_first(&take.backup_path)),
        uid => Some(uid.to_owned()),
    };
    let Some(uid) = uid.filter(|u| !u.is_empty()) else {
        return CutOff::OneFile;
    };
    let main = repaired(take.file_path.as_deref(), &uid);
    let copy = repaired(take.backup_path.as_deref(), &uid);
    let is_first = |p: &[Part], f: &Option<String>| {
        p.len() == 1 && f.as_deref().is_some_and(|f| Path::new(f) == p[0].path)
    };
    let main_is_one = is_first(&main, &take.file_path) && !main[0].whole;
    let copy_is_one = is_first(&copy, &take.backup_path) && !copy[0].whole;
    if (main_is_one || main.is_empty()) && (copy_is_one || copy.is_empty()) {
        return CutOff::OneFile;
    }
    let rate = u64::from(take.sample_rate.unwrap_or(48_000));
    let opts = recovery_options();
    let len = |parts: &[Part], one: bool| match one {
        true => repair(&parts[0].path, &opts, false).map_or(0, |(frames, _)| frames),
        false => length(parts),
    };
    let (main_len, copy_len) = (len(&main, main_is_one), len(&copy, copy_is_one));
    let near = AS_LONG_SECS * rate;
    let there = |which: &str, parts: &[Part]| match parts {
        [] => String::new(),
        p => format!("the {which} drive has it as {}", names(p)),
    };
    if main_is_one && main_len > 0 && main_len + near >= copy_len {
        take.notes = join_notes(&take.notes, &there("backup", &copy));
        take.backup_path = None;
        take.mirror_verified = Some(false);
        return CutOff::OneFile;
    }
    if copy_is_one && copy_len > 0 && copy_len + near >= main_len {
        let why = there("main", &main);
        take.notes = join_notes(&take.notes, &format!("this is the backup copy, {why}"));
        take.file_path = take.backup_path.take();
        take.mirror_verified = Some(false);
        return CutOff::OneFile;
    }
    let had_copy = take.backup_path.is_some();
    let (parts, other) = match main_len >= copy_len {
        true => (main, there("backup", &copy)),
        false => (copy, there("main", &main)),
    };
    if parts.is_empty() {
        return CutOff::OneFile;
    }
    if !other.is_empty() {
        take.notes = join_notes(&take.notes, &other);
    }
    take.backup_path = None;
    take.mirror_verified = had_copy.then_some(false);
    CutOff::Parts(parts)
}

impl DesktopEngine {
    /// IDs of all parts of the take `id` belongs to, newest first. Usually only itself.
    pub(crate) fn all_parts(&self, id: &str) -> Vec<String> {
        let takes = &self.state.takes;
        let Some(take) = takes.iter().find(|t| t.id == id) else {
            return Vec::new();
        };
        let key = |t: &TakeDto| {
            let first = first_stem(&t.filename).map(str::to_owned);
            let own = || t.filename.rsplit_once('.').map(|(stem, _)| stem.to_owned());
            let folder = Path::new(t.file_path.as_deref()?).parent()?.to_path_buf();
            Some((folder, first.or_else(own)?, t.wild_track))
        };
        let wanted = key(take);
        let same = |t: &&TakeDto| t.id == id || wanted.is_some() && key(t) == wanted;
        let found: Vec<_> = takes.iter().filter(same).collect();
        match found.iter().any(|t| first_stem(&t.filename).is_some()) {
            true => found.iter().map(|t| t.id.clone()).collect(),
            false => vec![id.to_owned()],
        }
    }

    /// A drive that was not done at STOP is now: list the parts that have come since, and give
    /// all of them their real length.
    pub(crate) fn list_late_parts(&mut self, id: &str, drive: &Arc<DriveStatus>) {
        let parts: Vec<Part> = drive.parts().into_iter().filter(|p| p.frames > 0).collect();
        if drive.parts().len() < 2 || !drive.is_closed() {
            return;
        }
        let Some(take) = self.state.takes.iter().find(|t| t.id == id).cloned() else {
            return;
        };
        let start = |p: &Part| {
            let time = read_metadata(&p.path).ok()?.bext?.time_reference;
            // The first part may lie on the other side of midnight.
            let day = crate::timecode::tc_clock::tc_day_samples(
                parse_frame_rate(&self.state.fps),
                take.sample_rate.unwrap_or(48_000),
            );
            Some((time + day - p.first % day) % day)
        };
        let Some(start) = parts.iter().find_map(start) else {
            return;
        };
        let mut changed = Vec::new();
        for new in entries(&take, &parts, start, &self.state.fps.clone()) {
            let listed = |t: &TakeDto| t.file_path == new.file_path;
            if let Some(t) = self.state.takes.iter_mut().find(|t| listed(t)) {
                let label = new.notes.split("; ").next().unwrap_or_default();
                t.notes = relabel(&t.notes, label);
                t.duration_secs = new.duration_secs;
                t.duration_tc = new.duration_tc;
                t.verified = new.verified;
                changed.push(t.clone());
                continue;
            }
            if !new
                .file_path
                .as_deref()
                .is_some_and(|f| Path::new(f).is_file())
            {
                continue;
            }
            let new = TakeDto {
                id: self.next_take_id(),
                sha256: None,
                ..new
            };
            let family = self.all_parts(id);
            let at = self.state.takes.iter().position(|t| family.contains(&t.id));
            self.state.takes.insert(at.unwrap_or(0), new.clone());
            changed.push(new);
        }
        let dir = PathBuf::from(self.recorder_primary_dir());
        crate::takes::persistence_bridge::persist_takes(&changed, &self.state, &dir);
        self.bump_state_rev();
    }
}

#[cfg(test)]
#[path = "take_parts_tests.rs"]
mod tests;
