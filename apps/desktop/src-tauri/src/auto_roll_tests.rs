use super::*;
use std::time::Instant;

use rr_timecode::{FrameRate, UserBits};

const SR: u32 = 48_000;
/// 25 fps: 1920 samples a frame.
const FRAME: u64 = 1_920;

/// A timecode box and an interface, looked at every 16 ms.
struct Set {
    roll: AutoRoll,
    abs: u64,
    generation: u32,
    /// Timecode began here.
    runs_from: Option<u64>,
    anchor: Option<LtcAnchor>,
    recording: bool,
    did: Vec<Do>,
    /// The next starts fail.
    fails: u32,
    input: Option<usize>,
    /// The program looks this often.
    every: u64,
}

impl Set {
    fn armed() -> Self {
        let mut roll = AutoRoll::default();
        roll.set_enabled(true);
        Self {
            roll,
            abs: 0,
            generation: 1,
            runs_from: None,
            anchor: None,
            recording: false,
            did: Vec::new(),
            fails: 0,
            input: Some(7),
            every: 16,
        }
    }

    fn wait(&mut self, ms: u64) -> &mut Self {
        for _ in 0..ms / self.every {
            self.abs += u64::from(SR) * self.every / 1_000;
            if let Some(from) = self.runs_from {
                // A frame is reported when it is over, from the second one on.
                let done = self.abs.saturating_sub(from) / FRAME;
                if done >= 2 {
                    let n = (done - 1) as u32;
                    self.anchor = Some(LtcAnchor {
                        tc: Timecode::new(
                            1,
                            (n / 1_500) as u8,
                            (n / 25 % 60) as u8,
                            (n % 25) as u8,
                        ),
                        rate: FrameRate::Fps25,
                        abs_frame: from + u64::from(n) * FRAME,
                        user_bits: UserBits::ZERO,
                    });
                }
            }
            let pos = TapPos {
                live: true,
                generation: self.generation,
                abs: self.abs,
                at: Instant::now(),
                sample_rate: SR,
            };
            let ltc = LiveLtcSnapshot {
                anchor: self.anchor,
                rate: None,
                locked: self.anchor.is_some(),
                channel_index: self.input,
                buffered_secs: 0,
            };
            let what = self.roll.step(&ltc, &pos, self.recording);
            match what {
                Some(Do::Start(_)) if self.fails > 0 => self.fails -= 1,
                Some(Do::Start(_)) => {
                    self.recording = true;
                    self.roll.started();
                }
                Some(Do::Stop) => self.recording = false,
                None => {}
            }
            self.did.extend(what);
        }
        self
    }

    fn camera(&mut self, runs: bool) -> &mut Self {
        self.runs_from = runs.then_some(self.abs);
        self
    }

    fn phase(&self) -> &'static str {
        self.roll.phase(true, self.recording)
    }
}

#[test]
fn a_camera_start_rolls_from_its_first_frame_and_its_stop_ends_the_take() {
    let mut s = Set::armed();
    s.wait(1_000);
    assert_eq!(s.phase(), "armed");
    let from = s.camera(true).abs;
    s.wait(400);
    assert!(s.did.is_empty(), "too short to be sure");
    s.wait(5_000);
    assert_eq!(s.did, [Do::Start(from)]);
    assert_eq!(s.phase(), "rolling");
    s.camera(false).wait(1_900);
    assert_eq!((s.did.len(), s.phase()), (1, "stopping"));
    s.wait(500);
    assert_eq!(s.did, [Do::Start(from), Do::Stop]);
    // And again, without a hand on it.
    let from = s.camera(true).abs;
    s.wait(1_000);
    assert_eq!(s.did.last(), Some(&Do::Start(from)));
}

#[test]
fn a_short_loss_does_not_cut_the_take() {
    let mut s = Set::armed();
    s.wait(1_000).camera(true).wait(3_000);
    s.camera(false).wait(1_500).camera(true).wait(5_000);
    assert_eq!((s.did.len(), s.phase()), (1, "rolling"));
}

#[test]
fn a_box_that_runs_all_day_rolls_nothing_until_it_starts_afresh() {
    let mut s = Set::armed();
    s.camera(true).wait(500);
    s.roll.set_enabled(true);
    s.wait(10_000);
    assert_eq!((s.did.len(), s.phase()), (0, "runs_already"));
    s.camera(false).wait(1_000).camera(true).wait(1_000);
    assert_eq!(s.did.len(), 1);
}

#[test]
fn a_stop_by_hand_counts_until_the_next_start_of_the_camera() {
    let mut s = Set::armed();
    s.wait(1_000).camera(true).wait(3_000);
    s.recording = false;
    s.wait(10_000);
    assert_eq!((s.did.len(), s.phase()), (1, "runs_already"));
    s.camera(false).wait(3_000);
    assert_eq!((s.did.len(), s.phase()), (1, "armed"));
    s.camera(true).wait(1_000);
    assert_eq!(s.did.len(), 2);
}

#[test]
fn a_take_begun_by_hand_is_never_stopped() {
    let mut s = Set::armed();
    s.wait(1_000);
    s.recording = true;
    s.wait(1_000)
        .camera(true)
        .wait(3_000)
        .camera(false)
        .wait(10_000);
    assert!(s.did.is_empty() && s.recording);
    assert_eq!(s.phase(), "by_hand");
}

#[test]
fn a_start_that_fails_is_tried_again_while_the_camera_runs() {
    let mut s = Set::armed();
    s.wait(1_000);
    s.fails = 1;
    let from = s.camera(true).abs;
    s.wait(800);
    assert_eq!((s.did.len(), s.recording), (1, false));
    s.wait(1_000);
    assert_eq!(
        (s.did.as_slice(), s.recording),
        ([Do::Start(from); 2].as_slice(), true)
    );
    // It never worked: nothing to stop either.
    let mut s = Set::armed();
    s.wait(1_000);
    s.fails = 9;
    s.camera(true).wait(1_000).camera(false).wait(5_000);
    assert_eq!(s.did.len(), 1);
}

#[test]
fn an_interface_that_comes_back_does_not_cut_the_take() {
    let mut s = Set::armed();
    s.wait(1_000).camera(true).wait(3_000);
    // Opened again: capture frames count from zero, the camera still runs.
    s.generation = 2;
    s.abs = 0;
    s.anchor = None;
    s.camera(true).wait(3_000);
    assert_eq!((s.did.len(), s.phase()), (1, "rolling"));
    s.camera(false).wait(3_000);
    assert_eq!(s.did.last(), Some(&Do::Stop));
}

#[test]
fn a_box_that_runs_when_the_program_opens_or_when_it_is_patched_rolls_nothing() {
    // The very first look, with the timecode already on the wire.
    let mut s = Set::armed();
    s.camera(true).wait(5_000);
    assert_eq!((s.did.len(), s.phase()), (0, "runs_already"));
    // Patched later on.
    let mut s = Set::armed();
    s.input = None;
    s.wait(3_000);
    s.input = Some(7);
    s.camera(true).wait(5_000);
    assert_eq!((s.did.len(), s.phase()), (0, "runs_already"));
}

#[test]
fn a_program_that_looks_away_still_records_from_the_first_frame() {
    let mut s = Set::armed();
    s.wait(1_000);
    let from = s.camera(true).abs;
    s.wait(200);
    s.every = 900;
    s.wait(900);
    s.every = 16;
    s.wait(2_000);
    assert_eq!(s.did, [Do::Start(from)]);
}

#[test]
fn a_take_begun_by_hand_while_the_camera_had_one_is_left_alone() {
    let mut s = Set::armed();
    s.wait(1_000).camera(true).wait(3_000);
    // STOP and REC between two looks.
    s.roll.begun_by_hand();
    s.camera(false).wait(10_000);
    assert_eq!((s.did.len(), s.recording), (1, true));
}

#[test]
fn after_a_crash_in_a_take_of_the_camera_it_goes_on_and_the_camera_still_ends_it() {
    let mut s = Set::armed();
    s.roll.carry_on();
    s.camera(true).wait(2_000);
    assert_eq!((s.did.len(), s.phase()), (1, "rolling"));
    s.camera(false).wait(3_000);
    assert_eq!((s.did.len(), s.did.last()), (2, Some(&Do::Stop)));
    // Only that once: a box that runs after a STOP by hand is left alone.
    s.camera(true).wait(3_000);
    s.recording = false;
    s.wait(5_000);
    assert_eq!((s.did.len(), s.phase()), (3, "runs_already"));
}

#[test]
fn after_a_crash_nothing_rolls_if_the_camera_was_cut_meanwhile() {
    let mut s = Set::armed();
    s.roll.carry_on();
    s.wait(5_000);
    assert!(s.did.is_empty());
}
