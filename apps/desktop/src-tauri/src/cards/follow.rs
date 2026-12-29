//! The copy of a take that still rolls. It is made from the file on the recording drive, which
//! grows meanwhile, so the recorder knows nothing of it and no card can hold it up. What is on
//! the drive no longer changes, except for the beginning of the file, which says how long it is.
//!
//! It is a copy like any other only after the take has been stopped, read back and compared.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::copy::{INCOMING, SPARE};

const BLOCK: usize = 1024 * 1024;
/// The beginning is written again this often: a card pulled out has a file that can be played.
const HEAD_EVERY: Duration = Duration::from_secs(4);

pub struct Follower {
    pub from: PathBuf,
    pub to: PathBuf,
    done: u64,
    head: Instant,
}

impl Follower {
    pub fn begin(from: &Path, card: &Path) -> io::Result<Self> {
        fs::metadata(card)?;
        let dir = card.join(INCOMING);
        fs::create_dir_all(&dir)?;
        let to = dir.join(from.file_name().unwrap_or_default());
        File::create(&to)?;
        Ok(Self {
            from: from.to_path_buf(),
            to,
            done: 0,
            head: Instant::now(),
        })
    }

    /// Bring over what is new. `Ok(false)` = there is no room for more.
    pub fn catch_up(&mut self, free: u64, go_on: &mut dyn FnMut() -> bool) -> io::Result<bool> {
        let mut from = File::open(&self.from)?;
        let mut to = OpenOptions::new().write(true).open(&self.to)?;
        let new = from.metadata()?.len().saturating_sub(self.done);
        if new.saturating_add(SPARE) > free {
            return Ok(false);
        }
        from.seek(SeekFrom::Start(self.done))?;
        to.seek(SeekFrom::Start(self.done))?;
        let mut buf = vec![0u8; BLOCK];
        // Not to the end of the file: it grows meanwhile, and this would never be over.
        let end = self.done + new;
        while self.done < end && go_on() {
            let n = from.read(&mut buf)?;
            if n == 0 {
                break;
            }
            to.write_all(&buf[..n])?;
            self.done += n as u64;
        }
        if self.head.elapsed() >= HEAD_EVERY {
            // First the sound, then the beginning that tells of it.
            to.sync_data()?;
            self.head(&mut from, &mut to, &mut buf)?;
            to.sync_data()?;
            self.head = Instant::now();
        }
        Ok(true)
    }

    fn head(&self, from: &mut File, to: &mut File, buf: &mut [u8]) -> io::Result<()> {
        from.seek(SeekFrom::Start(0))?;
        to.seek(SeekFrom::Start(0))?;
        let len = buf.len().min(usize::try_from(self.done).unwrap_or(BLOCK));
        let mut n = 0;
        while n < len {
            match from.read(&mut buf[n..len])? {
                0 => break,
                more => n += more,
            }
        }
        to.write_all(&buf[..n])
    }

    /// The take was stopped: the rest, the final beginning, and not a byte more.
    /// `file`: where it is now, if its name was changed since. False = stopped or no room.
    pub fn finish(
        mut self,
        file: &Path,
        free: u64,
        go_on: &mut dyn FnMut() -> bool,
    ) -> io::Result<bool> {
        self.from = file.to_path_buf();
        // The end may have been written anew when the file was closed.
        self.done = self.done.saturating_sub(BLOCK as u64);
        if !self.catch_up(free, go_on)? || !go_on() {
            return Ok(false);
        }
        let mut from = File::open(&self.from)?;
        let mut to = OpenOptions::new().write(true).open(&self.to)?;
        self.head(&mut from, &mut to, &mut vec![0u8; BLOCK])?;
        to.set_len(from.metadata()?.len())?;
        to.sync_all()?;
        let name = file.file_name().unwrap_or_default();
        fs::rename(&self.to, self.to.with_file_name(name))?;
        Ok(true)
    }
}

/// Copies nobody goes on with any more.
pub fn clear(card: &Path) {
    let dir = card.join(INCOMING);
    for f in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let _ = fs::remove_file(f.path());
    }
    let _ = fs::remove_dir(dir);
}
