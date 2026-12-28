//! A soft key of the console as a key of the recorder. It switches a mute group nothing is in:
//! on = the recorder rolls, or the take is circled. Both follow each other, so the light of the
//! key always tells the truth. What a bump must not do (end a take) needs two presses.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// After the console is there, its values first come in; none of them is a press.
const SETTLE: Duration = Duration::from_secs(2);
/// The second press comes within this time.
const TWICE: Duration = Duration::from_secs(1);
/// The own switching comes back within this time.
const ECHO: Duration = Duration::from_secs(1);
/// So long the recorder may take to do it. Then the light shows again what it really does.
const TO_ROLL: Duration = Duration::from_secs(2);
const TO_STOP: Duration = Duration::from_secs(5);
/// Time between two tries to switch the light, and after how many it is said.
const AGAIN: Duration = Duration::from_secs(1);
const TRIES: u32 = 3;

/// The key, for one connection to a console.
#[derive(Debug, Default)]
pub struct ConsoleKey {
    /// The light, and since when it is known.
    light: Option<bool>,
    since: Option<Instant>,
    /// What was switched from here and has not come back yet.
    echoes: VecDeque<(bool, Instant)>,
    /// The first of two presses.
    pressed: Option<Instant>,
    /// What the recorder was told to do, until it does.
    told: Option<(bool, Instant)>,
    switched: Option<Instant>,
    tries: u32,
}

impl ConsoleKey {
    /// Begin anew: until now the group was no key, but the light is known.
    pub fn restart(&mut self, light: Option<bool>, now: Instant) {
        *self = Self {
            light,
            since: light.map(|_| now),
            ..Self::default()
        };
    }

    /// The console says how the light is, `is` = how it should be. Returns what was pressed.
    /// `twice`: for this one it takes two presses.
    pub fn heard(&mut self, on: bool, is: bool, twice: Option<bool>, now: Instant) -> Option<bool> {
        let before = self.light.replace(on);
        let since = *self.since.get_or_insert(now);
        self.echoes.retain(|(_, t)| now - *t < ECHO);
        if self.echoes.front().is_some_and(|(e, _)| *e == on) {
            self.echoes.pop_front();
            self.switched = None;
            return None;
        }
        if before.is_none_or(|b| b == on) || now - since < SETTLE {
            return None;
        }
        if on == self.wanted(is, now) {
            return None;
        }
        if twice == Some(on) && !self.pressed.take().is_some_and(|t| now - t < TWICE) {
            self.pressed = Some(now);
            return None;
        }
        self.told = Some((on, now));
        Some(on)
    }

    /// What was pressed cannot be done: put the light right at once.
    pub fn refuse(&mut self) {
        self.told = None;
    }

    /// How the light has to be switched, if it is wrong. Ask often.
    pub fn switch(&mut self, is: bool, now: Instant) -> Option<bool> {
        let wanted = self.wanted(is, now);
        if self.light? == wanted {
            self.tries = 0;
            return None;
        }
        if now - self.since? < SETTLE || self.switched.is_some_and(|t| now - t < AGAIN) {
            return None;
        }
        self.switched = Some(now);
        self.tries = self.tries.saturating_add(1);
        self.echoes.push_back((wanted, now));
        Some(wanted)
    }

    /// The console does not let the light be switched.
    pub fn is_stuck(&self) -> bool {
        self.tries > TRIES
    }

    fn wanted(&mut self, is: bool, now: Instant) -> bool {
        if let Some((to, since)) = self.told {
            let patience = if to { TO_ROLL } else { TO_STOP };
            if is != to && now - since < patience {
                return to;
            }
            self.told = None;
        }
        is
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Desk {
        key: ConsoleKey,
        began: Instant,
    }

    impl Desk {
        fn heard(&mut self, ms: u64, on: bool, rolling: bool) -> Option<bool> {
            let now = self.began + Duration::from_millis(ms);
            self.key.heard(on, rolling, Some(false), now)
        }
        fn switch(&mut self, ms: u64, rolling: bool) -> Option<bool> {
            let now = self.began + Duration::from_millis(ms);
            self.key.switch(rolling, now)
        }
    }

    /// Settled, with the light as given.
    fn desk(on: bool) -> Desk {
        let (key, began) = (ConsoleKey::default(), Instant::now());
        let mut d = Desk { key, began };
        assert_eq!(d.heard(0, on, on), None);
        d
    }

    #[test]
    fn one_press_rolls_and_two_stop() {
        let mut d = desk(false);
        assert_eq!(d.heard(3000, true, false), Some(true));
        assert_eq!(d.switch(3010, false), None, "it is about to roll");
        assert_eq!(d.switch(3500, true), None);
        // A bump: the light comes back, the take goes on.
        assert_eq!(d.heard(9000, false, true), None);
        assert_eq!(d.switch(9001, true), Some(true));
        assert_eq!(d.heard(9010, true, true), None, "the echo");
        assert_eq!(
            d.heard(10_500, false, true),
            None,
            "too late for a second press"
        );
        assert_eq!(d.switch(10_501, true), Some(true));
        assert_eq!(d.heard(10_510, true, true), None);
        assert_eq!(d.heard(10_900, false, true), Some(false));
        assert_eq!(d.switch(10_910, true), None, "it is about to stop");
        assert_eq!(d.switch(11_500, false), None);
        assert_eq!(d.heard(12_000, true, false), Some(true));
    }

    #[test]
    fn the_light_follows_the_recorder_and_is_no_press() {
        let mut d = desk(false);
        assert_eq!(d.switch(3000, true), Some(true));
        assert_eq!(d.heard(3005, true, true), None);
        assert_eq!(d.switch(3010, false), Some(false), "stopped at once");
        assert_eq!(d.heard(3015, false, false), None);
        // Stop and roll again before the first echo is back.
        assert_eq!(d.switch(6000, true), Some(true));
        assert_eq!(d.heard(6005, true, true), None);
        assert_eq!(d.switch(7000, false), Some(false));
        assert_eq!(
            d.heard(7050, false, true),
            None,
            "an echo, not a first press"
        );
        assert_eq!(d.switch(7051, true), Some(true));
        assert_eq!(d.heard(7060, true, true), None);
        assert_eq!(d.heard(7500, false, true), None, "a first press");
    }

    #[test]
    fn nothing_starts_when_the_console_connects() {
        let mut d = desk(false);
        // The real values come after the first ones.
        assert_eq!(d.heard(300, true, false), None);
        assert_eq!(d.switch(400, false), None);
        assert_eq!(
            d.switch(2100, false),
            Some(false),
            "then the light goes out"
        );
        // Off while a take rolls: the take goes on, the light comes.
        let mut d = desk(true);
        assert_eq!(d.heard(300, false, true), None);
        assert_eq!(d.heard(400, true, true), None);
        assert_eq!(d.heard(500, false, true), None);
        assert_eq!(d.switch(2100, true), Some(true));
    }

    #[test]
    fn the_first_press_after_the_group_was_emptied_counts() {
        let mut d = desk(false);
        d.key.restart(Some(false), d.began + Duration::from_secs(9));
        assert_eq!(d.heard(12_000, true, false), Some(true));
        // While it is no key, what happens to the group is no press.
        d.key.restart(Some(true), d.began + Duration::from_secs(20));
        assert_eq!(d.switch(21_000, false), None);
        assert_eq!(d.switch(23_000, false), Some(false));
    }

    #[test]
    fn a_recorder_that_cannot_roll_puts_the_light_out() {
        let mut d = desk(false);
        assert_eq!(d.heard(3000, true, false), Some(true));
        assert_eq!(d.switch(4900, false), None);
        assert_eq!(d.switch(5100, false), Some(false));
        assert_eq!(d.heard(5110, false, false), None);
        assert_eq!(d.heard(6000, true, false), Some(true), "once more");
    }

    #[test]
    fn a_mark_is_one_press_and_what_cannot_be_done_goes_back() {
        let mut d = desk(false);
        let began = d.began;
        let at = |ms| began + Duration::from_millis(ms);
        assert_eq!(d.key.heard(true, false, None, at(3000)), Some(true));
        assert_eq!(d.key.heard(false, true, None, at(5000)), Some(false));
        // FALSE TAKE while it rolls: two presses, because it ends the take.
        assert_eq!(d.key.heard(true, false, Some(true), at(11_000)), None);
        assert_eq!(d.switch(11_010, false), Some(false));
        assert_eq!(d.key.heard(false, false, Some(true), at(11_020)), None);
        let second = d.key.heard(true, false, Some(true), at(11_500));
        assert_eq!(second, Some(true));
        assert_eq!(d.key.heard(false, true, None, at(14_000)), Some(false));
        assert_eq!(d.switch(14_010, true), None);
        d.key.refuse();
        assert_eq!(d.switch(14_020, true), Some(true));
    }

    #[test]
    fn a_light_that_does_not_change_is_said_and_not_hammered() {
        let mut d = desk(false);
        let tries = (3000..13_000)
            .step_by(50)
            .filter(|ms| d.switch(*ms, true).is_some());
        assert_eq!(tries.count(), 10);
        assert!(d.key.is_stuck());
        d.heard(13_000, true, true);
        assert_eq!(d.switch(13_001, true), None);
        assert!(!d.key.is_stuck());
    }
}
