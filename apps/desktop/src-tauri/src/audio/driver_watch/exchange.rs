//! How the app and its helper talk: a new folder in the temporary folder, with a name nobody can
//! guess. The app asks to stop with an empty file, the helper answers with `result.json`.
//!
//! The helper has more rights than whoever wrote its command line. So it only ever makes that one
//! new file, in a folder of this kind.

// The helper's side runs on Windows only; the tests use it everywhere.
#![cfg_attr(not(windows), allow(dead_code))]

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rr_diagnostics::DriverReport;
use serde::{Deserialize, Serialize};

pub const FLAG: &str = "--measure-drivers";
const PREFIX: &str = "rr-dpc-";
const RESULT: &str = "result.json";
const STOP: &str = "stop";
const HELD: &str = "app";
const LARGEST_RESULT: u64 = 16 * 1024;

/// What the app wants from the helper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    /// The helper ends when this program is gone. 0 = started by hand.
    pub app: u32,
    pub secs: u32,
    pub folder: PathBuf,
}

impl Order {
    /// The command line of the helper, flag first.
    pub fn write(&self) -> OsString {
        let mut line = OsString::from(format!("{FLAG} {} {} \"", self.app, self.secs));
        line.push(&self.folder);
        line.push("\"");
        line
    }

    /// Everything after the flag.
    pub fn read(mut args: impl Iterator<Item = OsString>) -> Option<Self> {
        let app = args.next()?.to_str()?.parse().ok()?;
        let secs: u32 = args.next()?.to_str()?.parse().ok()?;
        let folder = PathBuf::from(args.next()?);
        Some(Self {
            app,
            secs: secs.clamp(1, 600),
            folder,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Answer {
    Measured(DriverReport),
    Failed(String),
}

pub struct Exchange {
    folder: PathBuf,
    /// Open while the app waits. Windows then lets nobody swap the folder for a link to another
    /// place, where the helper with its rights would write.
    _held: Option<File>,
}

impl Exchange {
    /// The app's side.
    pub fn create(parent: &Path) -> std::io::Result<Self> {
        // Each of these is keyed with random numbers from the system.
        let part = || RandomState::new().hash_one(std::process::id());
        let folder = parent.join(format!("{PREFIX}{:016x}{:016x}", part(), part()));
        std::fs::create_dir(&folder)?;
        let mut held = OpenOptions::new();
        held.write(true).create_new(true);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut held, 0);
        let held = Some(held.open(folder.join(HELD))?);
        Ok(Self {
            folder,
            _held: held,
        })
    }

    /// The helper's side.
    pub fn open(folder: &Path) -> Option<Self> {
        let token = folder.file_name()?.to_str()?.strip_prefix(PREFIX)?;
        let ours = token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit());
        (ours && folder.is_absolute() && folder.is_dir()).then(|| Self {
            folder: folder.to_owned(),
            _held: None,
        })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn ask_to_stop(&self) {
        if let Err(e) = File::create(self.folder.join(STOP)) {
            crate::system::error_log::note_error("the measurement goes on to its end", e);
        }
    }

    /// The app has asked, or has given up and cleared the folder away.
    pub fn should_stop(&self) -> bool {
        self.folder.join(STOP).exists() || !self.folder.is_dir()
    }

    pub fn answer(&self, result: Result<DriverReport, String>) -> std::io::Result<()> {
        let answer = match result {
            Ok(r) => Answer::Measured(r),
            Err(e) => Answer::Failed(e),
        };
        let text = serde_json::to_vec(&answer)?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.folder.join(RESULT))?
            .write_all(&text)
    }

    /// `Err` = there is no answer that can be read.
    pub fn read(&self) -> Result<Result<DriverReport, String>, String> {
        let mut text = Vec::new();
        File::open(self.folder.join(RESULT))
            .and_then(|f| f.take(LARGEST_RESULT + 1).read_to_end(&mut text))
            .map_err(|_| "The measurement ended without a result".to_owned())?;
        let unreadable = || "The result cannot be read".to_owned();
        if text.len() as u64 > LARGEST_RESULT {
            return Err(unreadable());
        }
        match serde_json::from_slice(&text) {
            Ok(Answer::Measured(r)) if r.is_plausible() => Ok(Ok(r)),
            Ok(Answer::Failed(why)) if why.chars().count() <= 300 => Ok(Err(why)),
            _ => Err(unreadable()),
        }
    }

    pub fn remove(self) {
        let Self { folder, _held } = self;
        drop(_held);
        if let Err(e) = std::fs::remove_dir_all(&folder) {
            crate::system::error_log::note_error("the folder of the measurement stays", e);
        }
    }
}

/// Lets `Order::write` be checked without Windows: the way it splits a command line.
#[cfg(test)]
pub fn split(line: &std::ffi::OsStr) -> Vec<OsString> {
    let line = line.to_string_lossy();
    let (words, folder) = line.split_once('"').unwrap_or((&line, ""));
    words
        .split_whitespace()
        .chain([folder.trim_end_matches('"')])
        .map(OsString::from)
        .collect()
}
