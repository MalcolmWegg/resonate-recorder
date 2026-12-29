//! One recorder at a time. A second copy would share the settings, the take log and the LTC
//! output with the first and overwrite its takes in the log.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

const LOCK_FILE: &str = "running.lock";
const SHOW_FILE: &str = "show-window";

/// Keep it as long as the program runs. After a crash the system lets go of the lock.
pub struct OnlyCopy {
    _lock: Option<File>,
    show: PathBuf,
}

/// `None` = another copy is running. It has been asked to come to the front.
pub fn claim(dir: &Path) -> Option<OnlyCopy> {
    let show = dir.join(SHOW_FILE);
    let file = std::fs::create_dir_all(dir)
        .and_then(|()| {
            OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(dir.join(LOCK_FILE))
        })
        .ok();
    // A folder that cannot be written must not keep the recorder from starting.
    if let Some(Err(TryLockError::WouldBlock)) = file.as_ref().map(File::try_lock) {
        let _ = File::create(&show);
        return None;
    }
    let _ = std::fs::remove_file(&show);
    Some(OnlyCopy { _lock: file, show })
}

impl OnlyCopy {
    /// True once after somebody has started a second copy.
    pub fn asked_to_show(&self) -> bool {
        std::fs::remove_file(&self.show).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_copy_does_not_start_and_calls_the_first() {
        let dir = std::env::temp_dir().join(format!("rr-only-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = claim(&dir);
        assert!(first.is_some());
        assert!(claim(&dir).is_none(), "two recorders on one take log");
        assert!(first.as_ref().is_some_and(OnlyCopy::asked_to_show));
        assert!(!first.as_ref().is_some_and(OnlyCopy::asked_to_show));
        drop(first);
        assert!(claim(&dir).is_some(), "it cannot be started again");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
