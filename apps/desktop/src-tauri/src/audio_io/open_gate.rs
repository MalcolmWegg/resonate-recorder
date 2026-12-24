//! Waiting for a sound device to open.
//!
//! A device opens on a thread of its own, because a driver can take seconds or never come back.
//! Once the caller has given up, that thread must not touch anything shared any more: by then
//! another device may be in use.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// How the ID of an ASIO device begins.
pub const ASIO_PREFIX: &str = "ASIO: ";
/// Longer than any ASIO driver may take to open or close. Some start their hardware first.
pub const ASIO_PATIENCE: Duration = Duration::from_secs(15);

/// How long to wait for the device `id`.
pub fn open_timeout(id: &str) -> Duration {
    if id.trim_start_matches("out:").starts_with(ASIO_PREFIX) {
        // The driver's own limit comes first: it says what is wrong.
        ASIO_PATIENCE + Duration::from_secs(2)
    } else {
        Duration::from_secs(3)
    }
}

type Answer<T> = Result<T, String>;

/// The side that opens the device.
pub struct Opener<T> {
    late: Arc<Mutex<bool>>,
    answer: Sender<Answer<T>>,
}

/// The side that waits for it.
pub struct Waiting<T> {
    late: Arc<Mutex<bool>>,
    answer: Receiver<Answer<T>>,
}

pub fn opening<T>() -> (Opener<T>, Waiting<T>) {
    let (tx, rx) = mpsc::channel();
    let late = Arc::new(Mutex::new(false));
    let opener = Opener {
        late: Arc::clone(&late),
        answer: tx,
    };
    (opener, Waiting { late, answer: rx })
}

fn lock(late: &Mutex<bool>) -> MutexGuard<'_, bool> {
    late.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<T> Opener<T> {
    /// Do `f`, unless the caller has given up. It cannot give up while `f` runs.
    pub fn in_time<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        let late = lock(&self.late);
        (!*late).then(f)
    }

    pub fn answer(&self, a: Answer<T>) {
        let _ = self.answer.send(a);
    }
}

impl<T> Waiting<T> {
    pub fn wait(&self, limit: Duration, too_late: &str) -> Answer<T> {
        if let Ok(a) = self.answer.recv_timeout(limit) {
            return a;
        }
        let mut late = lock(&self.late);
        // It may have come in at the last moment.
        self.answer.try_recv().unwrap_or_else(|_| {
            *late = true;
            Err(too_late.to_owned())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_that_opens_too_late_changes_nothing() {
        let (opener, waiting) = opening::<u32>();
        let (go, may_go) = mpsc::channel::<()>();
        let shared = Arc::new(Mutex::new("the next device"));
        let theirs = Arc::clone(&shared);
        let slow = std::thread::spawn(move || {
            may_go.recv().expect("go");
            opener.in_time(|| {
                *theirs.lock().expect("lock") = "the late one";
                opener.answer(Ok(1));
            })
        });
        let r = waiting.wait(Duration::from_millis(20), "Timed out");
        assert_eq!(r, Err("Timed out".to_owned()));
        go.send(()).expect("go");
        assert!(slow.join().expect("thread").is_none());
        assert_eq!(*shared.lock().expect("lock"), "the next device");
    }

    #[test]
    fn a_device_that_opens_in_time_is_used() {
        let (opener, waiting) = opening::<u32>();
        assert!(opener.in_time(|| opener.answer(Ok(7))).is_some());
        assert_eq!(waiting.wait(Duration::ZERO, "Timed out"), Ok(7));
    }

    #[test]
    fn asio_gets_the_time_its_driver_may_take() {
        assert!(open_timeout("ASIO: Slow one") > ASIO_PATIENCE);
        assert!(open_timeout("out:ASIO: Slow one") > ASIO_PATIENCE);
        assert_eq!(open_timeout("Line In"), Duration::from_secs(3));
    }
}
