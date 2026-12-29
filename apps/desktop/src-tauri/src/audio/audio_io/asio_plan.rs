//! What to do when someone wants to use an ASIO device: go along with the driver that runs, or
//! start it again another way. A driver has one rate and is told once which directions it runs.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::devices::Need;

/// Which driver to run, and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wish {
    pub name: String,
    pub rate: Option<u32>,
    pub input: bool,
    pub output: bool,
}

/// The driver that runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runs {
    pub wish: Wish,
    /// Its real rate; the one asked for may not exist.
    pub rate: u32,
    /// It does not run both directions together: that was tried.
    pub one_way: bool,
    /// A recording gets its sound.
    pub records: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    Join,
    /// End it and start it like this.
    Again(Wish),
    /// Someone else uses it, perhaps only for another moment.
    Wait,
    OneWay,
}

impl Wish {
    pub fn new(name: &str, input: bool, need: Need) -> Self {
        Self {
            name: name.to_owned(),
            rate: need.rate,
            input: input || need.both,
            output: !input || need.both,
        }
    }

    fn has(&self, input: bool) -> bool {
        if input {
            self.input
        } else {
            self.output
        }
    }
}

impl Runs {
    /// `input`: which direction is wanted now.
    pub fn plan(&self, name: &str, input: bool, need: Need) -> Plan {
        if self.wish.name != name {
            return Plan::Wait;
        }
        // The input decides on the rate. What the driver was asked for before and does not have
        // is not asked for again.
        let wrong = |r: u32| r != self.rate && Some(r) != self.wish.rate;
        let other_rate = need.rate.filter(|r| input && wrong(*r));
        if self.wish.has(input) && other_rate.is_none() {
            return Plan::Join;
        }
        if !input && self.one_way {
            return Plan::OneWay;
        }
        if other_rate.is_some() && self.records {
            return Plan::Wait;
        }
        Plan::Again(Wish {
            name: name.to_owned(),
            rate: Some(other_rate.unwrap_or(self.rate)),
            input: true,
            // Without room for both, the recording comes first.
            output: !self.one_way,
        })
    }
}

/// How long the directions of a driver that is gone are remembered.
const REMEMBER: Duration = Duration::from_secs(10);

/// A driver that ended by itself. Everyone who used it comes back one after the other, and the
/// first starts it for all.
#[derive(Default)]
pub struct Lost(Option<(Wish, Instant)>);

impl Lost {
    pub fn ended(&mut self, runs: &Runs, now: Instant) {
        let rate = Some(runs.rate);
        let wish = Wish {
            rate,
            ..runs.wish.clone()
        };
        self.0 = Some((wish, now));
    }

    /// Someone is waiting for it to come back: leave the drivers alone.
    pub fn awaited(&self, now: Instant) -> bool {
        self.0
            .as_ref()
            .is_some_and(|(_, at)| now.saturating_duration_since(*at) < REMEMBER)
    }

    /// `wish`, with what the others will want. Every attempt makes it remember for longer.
    pub fn complete(&mut self, wish: Wish, now: Instant) -> Wish {
        let awaited = self.awaited(now);
        match self
            .0
            .as_mut()
            .filter(|(w, _)| awaited && w.name == wish.name)
        {
            None => wish,
            Some((was, at)) => {
                *at = now;
                Wish {
                    rate: wish.rate.filter(|_| wish.input).or(was.rate),
                    input: wish.input || was.input,
                    output: wish.output || was.output,
                    name: wish.name,
                }
            }
        }
    }

    pub fn is_back(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wish(input: bool, output: bool, rate: u32) -> Wish {
        Wish {
            name: "A".into(),
            rate: Some(rate),
            input,
            output,
        }
    }

    fn runs(input: bool, output: bool) -> Runs {
        Runs {
            wish: wish(input, output, 48_000),
            rate: 48_000,
            one_way: false,
            records: input,
        }
    }

    fn at(rate: u32) -> Need {
        Need {
            rate: Some(rate),
            both: false,
        }
    }

    #[test]
    fn input_and_output_share_one_driver() {
        assert_eq!(runs(true, true).plan("A", false, at(48_000)), Plan::Join);
        // Headphones never change the rate of a recording.
        assert_eq!(runs(true, true).plan("A", false, at(96_000)), Plan::Join);
        let again = Plan::Again(wish(true, true, 48_000));
        assert_eq!(runs(true, false).plan("A", false, at(96_000)), again);
        assert_eq!(runs(true, true).plan("B", true, at(48_000)), Plan::Wait);
        let one_way = Runs {
            one_way: true,
            ..runs(true, false)
        };
        assert_eq!(one_way.plan("A", false, at(48_000)), Plan::OneWay);
        assert_eq!(one_way.plan("A", true, at(48_000)), Plan::Join);
        let output_only = Runs {
            one_way: true,
            ..runs(false, true)
        };
        let input_first = Plan::Again(wish(true, false, 48_000));
        assert_eq!(output_only.plan("A", true, at(48_000)), input_first);
    }

    #[test]
    fn a_new_rate_waits_for_the_recording_and_is_asked_for_once() {
        let idle = Runs {
            records: false,
            ..runs(true, true)
        };
        let again = Plan::Again(wish(true, true, 96_000));
        assert_eq!(idle.plan("A", true, at(96_000)), again);
        assert_eq!(runs(true, true).plan("A", true, at(96_000)), Plan::Wait);
        let has_not = Runs {
            wish: wish(true, true, 96_000),
            ..idle
        };
        assert_eq!(has_not.plan("A", true, at(96_000)), Plan::Join);
    }

    #[test]
    fn after_a_crash_the_first_to_come_back_starts_it_for_all() {
        let (mut lost, t0) = (Lost::default(), Instant::now());
        let output = || Wish::new("A", false, at(96_000));
        assert_eq!(lost.complete(output(), t0), wish(false, true, 96_000));
        lost.ended(&runs(true, true), t0);
        let secs = |s| t0 + Duration::from_secs(s);
        let all = wish(true, true, 48_000);
        assert_eq!(lost.complete(output(), secs(9)), all);
        assert_eq!(lost.complete(output(), secs(18)), all, "still trying");
        assert!(lost.awaited(secs(20)) && !lost.awaited(secs(30)));
        assert_eq!(lost.complete(output(), secs(30)), output(), "given up");
        lost.ended(&runs(true, true), t0);
        lost.is_back();
        assert_eq!(lost.complete(output(), t0), output());
        lost.ended(&runs(true, true), t0);
        let other = Wish::new("B", true, at(48_000));
        assert_eq!(lost.complete(other.clone(), t0), other);
    }
}
