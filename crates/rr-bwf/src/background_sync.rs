//! Forces a growing file onto the drive from a thread of its own.
//!
//! A drive may need a second or more for that. The writer goes on handing sound to the system
//! meanwhile, so if the app dies in that time, the sound is already out of its memory.

use std::fs::OpenOptions;
use std::io;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

/// How far the writer may run ahead of a drive that does not finish. After that it waits, so
/// a drive that hangs is noticed and does not fill the memory of the computer.
const MAX_AHEAD: Duration = Duration::from_secs(2);

pub(crate) struct BackgroundSync {
    ask: Sender<()>,
    done: Receiver<io::Result<()>>,
    since: Option<Instant>,
}

impl BackgroundSync {
    /// The file is opened a second time: Windows lets calls on one handle wait for each other.
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        Self::start(move || file.sync_data())
    }

    pub fn start(mut sync: impl FnMut() -> io::Result<()> + Send + 'static) -> io::Result<Self> {
        let (ask, asked) = mpsc::channel();
        let (tell, done) = mpsc::channel();
        std::thread::Builder::new()
            .name("rr-sync".into())
            .spawn(move || {
                while asked.recv().is_ok() {
                    if tell.send(sync()).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            ask,
            done,
            since: None,
        })
    }

    /// `true` = nothing is under way. Passes on what went wrong with the last one.
    pub fn is_idle(&mut self) -> io::Result<bool> {
        let Some(since) = self.since else {
            return Ok(true);
        };
        if since.elapsed() >= MAX_AHEAD {
            return self.wait().map(|()| true);
        }
        match self.done.try_recv() {
            Ok(r) => {
                self.since = None;
                r.map(|()| true)
            }
            Err(mpsc::TryRecvError::Empty) => Ok(false),
            Err(mpsc::TryRecvError::Disconnected) => Err(stopped()),
        }
    }

    pub fn begin(&mut self) -> io::Result<()> {
        self.ask.send(()).map_err(|_| stopped())?;
        self.since = Some(Instant::now());
        Ok(())
    }

    /// Wait for the one under way, if any.
    pub fn wait(&mut self) -> io::Result<()> {
        match self.since.take() {
            Some(_) => self.done.recv().unwrap_or_else(|_| Err(stopped())),
            None => Ok(()),
        }
    }
}

fn stopped() -> io::Error {
    io::Error::other("the thread that secures the file stopped")
}
