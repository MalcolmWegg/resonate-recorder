//! A drive that is asked for a new file.

use super::parts::Home;
#[cfg(test)]
use super::parts::FAULT;
use super::{ChannelMap, ClosedAtEnd, DriveStatus, DriveWriter, Msg, NO_ANSWER};
use rr_bwf::{extended_windows_path, PolyBwfWriter, WriterConfig};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Instant;

/// Why a drive did not open the take's file.
#[derive(Debug)]
pub enum NotOpened {
    /// There is a file of that name, whatever the list of names said. Another name will do.
    NameTaken(String),
    Failed(String),
}

pub(super) enum Ask {
    /// Open a new file of this name. A file opened before is not wanted any more.
    Open(String),
    /// The take is in the file that is open.
    Keep,
}

/// A drive that is being asked for the file names it already has, and then for a new file.
pub struct OpeningDrive {
    pub(super) dir: PathBuf,
    pub(super) names: Receiver<Result<HashSet<String>, String>>,
    pub(super) ask: Sender<Ask>,
    pub(super) opened: Receiver<Result<(), NotOpened>>,
    pub(super) tx: Sender<Msg>,
    pub(super) in_ch: usize,
    pub(super) status: Arc<DriveStatus>,
}

pub(super) fn answer<T, E: From<String>>(
    rx: &Receiver<Result<T, E>>,
    until: Instant,
) -> Result<T, E> {
    match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
        Ok(r) => r,
        Err(RecvTimeoutError::Timeout) => Err(NO_ANSWER.to_owned().into()),
        Err(RecvTimeoutError::Disconnected) => Err("the disk writer stopped".to_owned().into()),
    }
}

/// Opens files until one is kept. `None` = the take rolls without this drive.
pub(super) fn open_as_asked(
    folder: &Path,
    config: &WriterConfig,
    asked: &Receiver<Ask>,
    opened: &Sender<Result<(), NotOpened>>,
) -> Option<PolyBwfWriter> {
    let mut file = None;
    while let Ok(Ask::Open(name)) = asked.recv().inspect_err(|_| discard(&mut file)) {
        discard(&mut file);
        let answer = match PolyBwfWriter::create(folder.join(name), config.clone()) {
            Ok(f) => {
                file = Some(f);
                Ok(())
            }
            Err(e) if e.is_name_taken() => Err(NotOpened::NameTaken(e.to_string())),
            Err(e) => Err(NotOpened::Failed(e.to_string())),
        };
        if opened.send(answer).is_err() {
            discard(&mut file); // too late
            return None;
        }
    }
    file
}

/// Only ever a file made here a moment ago, with no sound in it.
pub(super) fn discard(file: &mut Option<PolyBwfWriter>) {
    if let Some(f) = file.take() {
        let path = extended_windows_path(f.path());
        drop(f);
        let _ = std::fs::remove_file(path);
    }
}

pub(super) fn names_in(dir: &Path) -> std::io::Result<HashSet<String>> {
    let dir = extended_windows_path(dir);
    std::fs::create_dir_all(&dir)?;
    Ok(std::fs::read_dir(&dir)?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_uppercase())
        .collect())
}

impl From<String> for NotOpened {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

impl OpeningDrive {
    /// Start the drive's thread. Nothing here waits for the drive. `day` = samples from midnight
    /// to midnight in the take's timecode.
    pub fn begin(
        dir: PathBuf,
        mut config: WriterConfig,
        map: ChannelMap,
        day: u64,
    ) -> Result<Self, String> {
        config.never_overwrite = true;
        let (names_tx, names) = mpsc::channel();
        let (ask, asked) = mpsc::channel();
        let (opened_tx, opened) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(DriveStatus::default());
        let (st, in_ch) = (Arc::clone(&status), map.in_ch);
        let home = Home {
            folder: dir.clone(),
            config,
            map,
            day,
            #[cfg(test)]
            fault: FAULT.with_borrow(Clone::clone),
        };
        crate::system::fast_thread::spawn("rr-drive", move || {
            crate::system::fast_thread::for_disk();
            let _closed = ClosedAtEnd(Arc::clone(&st));
            let _ = names_tx.send(names_in(&home.folder).map_err(|e| e.to_string()));
            if let Some(file) = open_as_asked(&home.folder, &home.config, &asked, &opened_tx) {
                super::parts::write_until_end(file, &rx, &home, &st);
            }
        })?;
        Ok(Self {
            dir,
            names,
            ask,
            opened,
            tx,
            in_ch,
            status,
        })
    }

    /// The names already in the folder (upper case).
    pub fn names(&self, until: Instant) -> Result<HashSet<String>, String> {
        #[cfg(test)]
        if super::BLIND.get() {
            return answer(&self.names, until).map(|_| HashSet::new());
        }
        answer(&self.names, until)
    }

    /// Ask for a new file, instead of the one asked for before. Does not wait.
    pub fn open(&self, name: &str) {
        let _ = self.ask.send(Ask::Open(name.to_owned()));
    }

    /// Did that work? If this is dropped instead of kept, the new file goes away again.
    pub fn opened(&self, until: Instant) -> Result<(), NotOpened> {
        answer(&self.opened, until)
    }

    /// The take is in the open file `name`.
    pub fn keep(self, name: &str) -> DriveWriter {
        let _ = self.ask.send(Ask::Keep);
        DriveWriter {
            path: self.dir.join(name),
            status: self.status,
            tx: self.tx,
            in_ch: self.in_ch,
        }
    }
}
