//! A job beside the take: headphones, LTC, the safety tape. What goes wrong in one of them must
//! never cost the take a sample, so a fault ends there, is told, and the job gets a rest before
//! it is tried again.

use std::panic::{catch_unwind, AssertUnwindSafe};

/// Rest after the first fault, in seconds of sound. It doubles with every further one.
const FIRST_REST: u64 = 1;
const LONGEST_REST: u64 = 60;
/// Seconds of sound without a fault until the job counts as well again.
const WELL_AFTER: u64 = 10;

/// Counts in frames of sound, not by the clock: a held-up computer changes nothing.
#[derive(Default)]
pub(crate) struct SideJob {
    rest: u64,
    /// Length of the last rest in seconds, 0 = there was none.
    last_rest: u64,
    good: u64,
}

impl SideJob {
    /// Do `job` for a block of `frames`. `None` = it had a fault, or still rests from one.
    pub fn run<T>(&mut self, frames: u64, rate: u32, job: impl FnOnce() -> T) -> Option<T> {
        if self.rest > 0 {
            self.rest = self.rest.saturating_sub(frames);
            return None;
        }
        let rate = u64::from(rate.max(1));
        // Whatever a job leaves half done has to be safe to use again: see the callers.
        let Ok(done) = catch_unwind(AssertUnwindSafe(job)) else {
            self.last_rest = (self.last_rest * 2).clamp(FIRST_REST, LONGEST_REST);
            self.rest = self.last_rest * rate;
            self.good = 0;
            return None;
        };
        if self.last_rest > 0 {
            self.good += frames;
            if self.good >= WELL_AFTER * rate {
                *self = Self::default();
            }
        }
        Some(done)
    }

    /// It had a fault and is not known to be well again.
    pub fn is_failing(&self) -> bool {
        self.last_rest > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_with_a_fault_rests_ever_longer_and_can_get_well() {
        let mut job = SideJob::default();
        assert_eq!(job.run(480, 48_000, || 7), Some(7));
        assert!(!job.is_failing());
        // Ten minutes of 10 ms blocks with a job that always fails.
        let mut tried = Vec::new();
        for n in 0..60_000u32 {
            let r = job.run(480, 48_000, || {
                tried.push(n / 100);
                panic!("on purpose");
            });
            assert!(r.is_none() && job.is_failing());
        }
        assert_eq!(tried[..6], [0, 1, 3, 7, 15, 31], "{tried:?}");
        assert!(tried.len() < 17, "{tried:?}");
        // The cause is gone.
        let blocks = (0..60_000).find(|_| {
            job.run(480, 48_000, || ());
            !job.is_failing()
        });
        assert!(blocks.is_some_and(|b| b < 7_100), "{blocks:?}");
    }
}
