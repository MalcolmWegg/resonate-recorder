//! The reports and checksum lists of one roll, beside its takes, on every drive.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rr_bwf::sanitize_component;
use rr_storage::{
    hash_file_while, FileChecksums, MhlEntry, RollManifest, StorageError, StreamHasher,
};

use crate::cart::types::{FullStateDto, TakeDto};
use crate::script::report_bridge::save_roll_report;

const REPORTS: [&str; 4] = ["pdf", "csv", "ale", "rpp"];
/// What is handed over. The rest of the folder is the app's own.
const HANDED_OVER: [&str; 8] = ["wav", "rf64", "srt", "txt", "pdf", "csv", "ale", "rpp"];

/// Files read back since the start, so that a job a take has interrupted gets on.
#[derive(Debug, Default)]
pub struct Known(HashMap<PathBuf, (u64, SystemTime, FileChecksums)>);

impl Known {
    pub fn read(
        &mut self,
        path: &Path,
        go_on: &mut dyn FnMut() -> bool,
    ) -> Result<FileChecksums, StorageError> {
        if let (Some((len, at, sums)), Some(now)) = (self.0.get(path), stamp(path)) {
            if (*len, *at) == now {
                return Ok(sums.clone());
            }
        }
        self.read_again(path, go_on)
    }

    fn read_again(
        &mut self,
        path: &Path,
        go_on: &mut dyn FnMut() -> bool,
    ) -> Result<FileChecksums, StorageError> {
        self.0.remove(path);
        let before = stamp(path);
        let sums = hash_file_while(path, go_on)?;
        if let Some((len, at)) = before {
            self.0.insert(path.to_path_buf(), (len, at, sums.clone()));
        }
        Ok(sums)
    }

    pub fn remember(&mut self, path: &Path, sums: &FileChecksums) {
        if let Some((len, at)) = stamp(path) {
            self.0.insert(path.to_path_buf(), (len, at, sums.clone()));
        }
    }
}

fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = path.metadata().ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

pub fn has_lists(folders: &[PathBuf], roll: &str) -> bool {
    folders.iter().any(|f| list_path(f, roll).is_file())
}

pub fn list_path(folder: &Path, roll: &str) -> PathBuf {
    let name = sanitize_component(roll);
    folder.join(&name).join(format!("{name}.mhl"))
}

#[derive(Debug, Default)]
pub struct Written {
    /// Files in the list of the first drive.
    pub files: usize,
    /// Drives that have a list.
    pub drives: usize,
    pub problems: Vec<String>,
}

/// `None` = a take began.
pub fn write(
    state: &FullStateDto,
    roll: &str,
    folders: &[PathBuf],
    known: &mut Known,
    tell: &dyn Fn(String),
    go_on: &mut dyn FnMut() -> bool,
) -> Option<Written> {
    let mut out = Written::default();
    if folders.is_empty() {
        out.problems.push("no recording drive answers".into());
        return Some(out);
    }
    let name = sanitize_component(roll);
    if !(state.takes.iter()).any(|t| sanitize_component(&t.roll) == name) {
        for folder in folders {
            set_aside(folder, &name);
        }
        return Some(out);
    }
    tell(format!("Roll {roll}: writing the reports"));
    for format in REPORTS {
        if !go_on() {
            return None;
        }
        match save_roll_report(state, roll, format, folders) {
            Ok(done) => (done.not_saved).iter().for_each(|why| {
                out.problems
                    .push(format!("{format} report not saved: {why}"))
            }),
            Err(why) => out.problems.push(format!("no {format} report: {why}")),
        }
    }
    for folder in folders {
        let tell = |n: usize, of: usize| {
            let drive = folder.display();
            tell(format!(
                "Roll {roll}: reading file {n} of {of} back from {drive}"
            ));
        };
        match write_list(state, roll, folder, known, &tell, go_on) {
            Ok(files) => {
                out.drives += 1;
                out.files = out.files.max(files);
            }
            Err(StorageError::Stopped) => return None,
            Err(StorageError::ChecksumMismatch { path, .. }) => out.problems.push(format!(
                "{} is not what was recorded, so this drive gets no new checksum list",
                path.display()
            )),
            Err(e) => out
                .problems
                .push(format!("no checksum list on {}: {e}", folder.display())),
        }
    }
    Some(out)
}

/// The state of a roll that its lists on a card were written for. `file`: what a take is called
/// there, if it is on the card.
pub fn stamp_of<'a>(
    state: &FullStateDto,
    roll: &str,
    file: impl Fn(&TakeDto) -> Option<&'a str>,
) -> String {
    let mut all = StreamHasher::new();
    for t in state.takes.iter().filter(|t| t.roll == roll) {
        let what = (&t.id, &t.sha256, &t.notes, t.circled, t.false_take, file(t));
        all.update(format!("{what:?}").as_bytes());
    }
    all.finalize().sha256_hex
}

/// Reports and the checksum list of one roll on a card. `there`: the takes as they are on it.
/// The reports tell of the whole roll, the list only of files this card has. `None` = stopped.
pub fn write_on_card(
    state: &FullStateDto,
    there: &FullStateDto,
    roll: &str,
    card: &Path,
    known: &mut Known,
    go_on: &mut dyn FnMut() -> bool,
) -> Option<Vec<String>> {
    let name = sanitize_component(roll);
    let on_it = |t: &&TakeDto| t.file_path.is_some() && sanitize_component(&t.roll) == name;
    if !there.takes.iter().any(|t| on_it(&t)) {
        set_aside(card, &name);
        return Some(Vec::new());
    }
    let mut problems = Vec::new();
    for format in REPORTS {
        if !go_on() {
            return None;
        }
        if let Err(why) = save_roll_report(state, roll, format, &[card.to_path_buf()]) {
            problems.push(format!("no {format} report on the card: {why}"));
        }
    }
    match write_list(there, roll, card, known, &|_, _| {}, go_on) {
        Ok(_) => {}
        Err(StorageError::Stopped) => return None,
        Err(StorageError::ChecksumMismatch { path, .. }) => problems.push(format!(
            "{} on the card is not what was recorded. Do not hand it over",
            path.display()
        )),
        Err(e) => problems.push(format!("no checksum list on the card: {e}")),
    }
    Some(problems)
}

/// The roll has no takes any more (deleted, or given to another roll). Its lists and reports
/// would tell of files that are not there.
fn set_aside(folder: &Path, name: &str) {
    let dir = folder.join(name);
    if !dir.join(format!("{name}.mhl")).is_file() {
        return;
    }
    let ours = |p: &PathBuf| {
        let ext = p.extension().unwrap_or_default().to_string_lossy();
        let ext = ext.to_ascii_lowercase();
        let file = p.file_name().unwrap_or_default().to_string_lossy();
        ["mhl", "sha256"].contains(&&*ext) || REPORTS.contains(&&*ext) && file.contains(name)
    };
    let old = folder.join(rr_storage::REPLACED);
    let all = fs::read_dir(&dir).into_iter().flatten().flatten();
    for path in all.map(|e| e.path()).filter(ours) {
        if let (Some(file), Ok(())) = (path.file_name(), fs::create_dir_all(&old)) {
            let _ = fs::rename(&path, rr_bwf::resolve_collision(&old.join(file)));
        }
    }
}

/// What is handed over of a roll's folder.
pub fn files_of(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let all = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    let mut files: Vec<PathBuf> = (all.into_iter().map(|e| e.path()))
        .filter(|p| p.is_file() && is_handed_over(p))
        .collect();
    files.sort();
    Ok(files)
}

/// Read every file of the roll back from this drive and write the list. A take that is not what
/// was recorded must not get a checksum that calls it good.
fn write_list(
    state: &FullStateDto,
    roll: &str,
    folder: &Path,
    known: &mut Known,
    tell: &dyn Fn(usize, usize),
    go_on: &mut dyn FnMut() -> bool,
) -> Result<usize, StorageError> {
    let dir = folder.join(sanitize_component(roll));
    let mut list = RollManifest::begin(roll);
    let files = files_of(&dir)?;
    for (n, path) in (1..).zip(&files) {
        tell(n, files.len());
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let full = path.to_string_lossy();
        let recorded = state
            .takes
            .iter()
            .find(|t| {
                t.file_path.as_deref() == Some(&*full) || t.backup_path.as_deref() == Some(&*full)
            })
            .and_then(|t| t.sha256.clone());
        let mut sums = known.read(path, go_on)?;
        if let Some(want) = recorded {
            if sums.sha256_hex != want {
                sums = known.read_again(path, go_on)?;
            }
            if sums.sha256_hex != want {
                return Err(StorageError::ChecksumMismatch {
                    path: path.clone(),
                    expected: want,
                    actual: sums.sha256_hex,
                });
            }
        }
        list.upsert(MhlEntry::of_file(name, path, &sums));
    }
    list.write_to_dir(&dir)?;
    Ok(files.len())
}

fn is_handed_over(path: &Path) -> bool {
    let hidden = path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with('.'));
    let ext = path.extension().unwrap_or_default().to_string_lossy();
    !hidden && HANDED_OVER.iter().any(|x| ext.eq_ignore_ascii_case(x))
}
