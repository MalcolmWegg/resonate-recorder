//! What held up the sound worker the longest, for whoever looks for the cause of a loss.

use std::time::{Duration, Instant};

pub(super) struct Slowest {
    last: Instant,
    longest: Duration,
    step: &'static str,
}

impl Default for Slowest {
    fn default() -> Self {
        Self {
            last: Instant::now(),
            longest: Duration::ZERO,
            step: "",
        }
    }
}

impl Slowest {
    /// The worker has just done `step`.
    pub fn did(&mut self, step: &'static str) {
        let now = Instant::now();
        let took = now.duration_since(self.last);
        self.last = now;
        if took > self.longest {
            (self.longest, self.step) = (took, step);
        }
    }

    /// The longest step since this was asked last.
    pub fn tell(&mut self) -> String {
        let took = std::mem::take(&mut self.longest);
        format!("{} ms for {}", took.as_millis(), self.step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_step_is_told_once() {
        let mut s = Slowest::default();
        s.did("a");
        std::thread::sleep(Duration::from_millis(30));
        s.did("b");
        s.did("c");
        assert!(s.tell().ends_with(" ms for b"));
        s.did("d");
        assert!(s.tell().ends_with(" ms for d"));
    }
}
