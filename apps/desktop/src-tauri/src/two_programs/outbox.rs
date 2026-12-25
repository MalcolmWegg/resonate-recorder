//! What waits to be sent to the other program. Leaving something here never waits: the sound
//! and the meters must not depend on how fast a window reads.

use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::wire::{self, Frame, Head};

/// The other side has not taken a message for so long: it hangs.
const STUCK: Duration = Duration::from_secs(20);
/// So much time to go away after the last message.
const GOODBYE: Duration = Duration::from_secs(8);
/// Only the newest of these is worth sending.
const METERS: &str = "meter-frame";

#[derive(Default)]
struct Waiting {
    frames: VecDeque<Frame>,
    /// Being written since.
    writing: Option<Instant>,
    /// Nothing more is taken since.
    closed: Option<Instant>,
}

#[derive(Default)]
pub struct Outbox {
    waiting: Mutex<Waiting>,
    more: Condvar,
}

fn is_meters(f: &Frame) -> bool {
    matches!(&f.head, Head::Event { name } if name == METERS)
}

impl Outbox {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn push(&self, frame: impl Into<Frame>) {
        let frame = frame.into();
        let mut w = self.lock();
        if w.closed.is_some() {
            return;
        }
        if is_meters(&frame) {
            w.frames.retain(|f| !is_meters(f));
        }
        w.frames.push_back(frame);
        self.more.notify_one();
    }

    /// What is there still goes out, then the pipe is closed.
    pub fn close(&self) {
        self.lock().closed.get_or_insert_with(Instant::now);
        self.more.notify_one();
    }

    /// Hopeless: the other program has to be ended.
    pub fn is_stuck(&self, now: Instant) -> bool {
        let w = self.lock();
        let longer = |since: Option<Instant>, limit| {
            since.is_some_and(|t| now.saturating_duration_since(t) > limit)
        };
        longer(w.writing, STUCK) || longer(w.closed, GOODBYE)
    }

    /// Send until closed or until the other side is gone.
    pub fn pour(&self, mut to: impl Write) {
        while let Some(frame) = self.next() {
            let done = wire::write(&mut to, &frame);
            self.lock().writing = None;
            if done.is_err() {
                self.close();
                self.lock().frames.clear();
            }
        }
    }

    fn next(&self) -> Option<Frame> {
        let mut w = self.lock();
        loop {
            if let Some(f) = w.frames.pop_front() {
                w.writing = Some(Instant::now());
                return Some(f);
            }
            if w.closed.is_some() {
                return None;
            }
            w = self.more.wait(w).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    fn event(name: &str, body: &str) -> Frame {
        Frame {
            head: Head::Event { name: name.into() },
            body: body.into(),
        }
    }

    #[test]
    fn a_slow_window_gets_the_newest_meters_and_every_other_message() {
        let out = Outbox::default();
        for i in 0..1000 {
            out.push(event(METERS, &i.to_string()));
            if i % 100 == 0 {
                out.push(event("state-sync", &i.to_string()));
            }
        }
        out.push(Head::End);
        out.close();
        out.push(Head::Front);
        let mut pipe = Vec::new();
        out.pour(&mut pipe);
        let mut from = &pipe[..];
        let mut got = Vec::new();
        while let Some(f) = wire::read(&mut from).expect("read") {
            got.push(f);
        }
        assert_eq!(got.len(), 12);
        assert_eq!(got[10], event(METERS, "999"));
        assert_eq!(got[11].head, Head::End);
    }

    #[test]
    fn a_window_that_reads_nothing_is_found_out() {
        struct Never<'a>(&'a Outbox);
        impl Write for Never<'_> {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                let now = Instant::now();
                assert!(!self.0.is_stuck(now));
                assert!(self.0.is_stuck(now + STUCK + Duration::from_secs(1)));
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let out = Outbox::default();
        out.push(Head::Front);
        out.push(Head::Front);
        // Comes back although nobody closed it: the other side is gone.
        out.pour(Never(&out));
        assert!(!out.is_stuck(Instant::now()));
        assert!(out.is_stuck(Instant::now() + GOODBYE * 2), "never leaves");
    }
}
