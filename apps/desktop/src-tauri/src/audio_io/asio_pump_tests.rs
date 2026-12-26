use super::super::asio_ring::ring_tests::{plain, Plain, FMT};
use super::super::asio_ring::DriverEnd;
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

const MS: u64 = 1_000_000;

struct Rig {
    driver: DriverEnd<Plain>,
    pump: Pump<Plain>,
    users: Arc<Users>,
}

fn rig(fmt: Format) -> Rig {
    let (mem, users) = (plain(&fmt), Arc::new(Users::default()));
    let end = RecorderEnd::new(mem.clone(), fmt).expect("recorder");
    Rig {
        driver: DriverEnd::new(mem, fmt).expect("driver"),
        pump: Pump::new(end, fmt, Arc::clone(&users)),
        users,
    }
}

impl Rig {
    /// One block at `at`; returns the first sample played, `None` for silence.
    fn block(&mut self, at: u64, sample: f32) -> Option<f32> {
        let mut heard = None;
        self.driver.block(
            at,
            |o| heard = o.map(|o| f32::from_bits(o[0].load(Ordering::Relaxed))),
            |i| {
                i.iter()
                    .for_each(|w| w.store(sample.to_bits(), Ordering::Relaxed))
            },
        );
        heard
    }
}

type Got = Arc<Mutex<Vec<(f32, u64, u64)>>>;

fn recorder(got: &Got) -> Record {
    let got = Arc::clone(got);
    Box::new(move |b| {
        let g = (b.samples[0], b.age.as_millis() as u64, b.skipped);
        got.lock().expect("got").push(g);
    })
}

fn quiet() -> Gone {
    Box::new(|_| {})
}

#[test]
fn the_recording_gets_every_block_with_its_age_and_what_is_missing() {
    let mut r = rig(FMT);
    let got = Got::default();
    r.users.record(recorder(&got), quiet());
    assert_eq!(r.pump.turn(|| 0), Ok(false));
    r.block(100 * MS, 1.0);
    r.block(110 * MS, 2.0);
    assert_eq!(r.pump.turn(|| 112 * MS), Ok(true));
    assert_eq!(*got.lock().expect("got"), [(1.0, 12, 0), (2.0, 2, 0)]);
    got.lock().expect("got").clear();
    // Held up for 3 s: about 2.5 s fit, the rest is counted.
    for i in 0..300 {
        r.block((120 + i * 10) * MS, 3.0);
    }
    assert_eq!(r.pump.turn(|| 3_120 * MS), Ok(true));
    r.block(3_120 * MS, 4.0);
    assert_eq!(r.pump.turn(|| 3_120 * MS), Ok(true));
    let got = got.lock().expect("got");
    let last = got[got.len() - 1];
    let whole = (got.len() as u64 - 1) * 480 + last.2;
    assert_eq!((last.0, whole), (4.0, 300 * 480));
}

#[test]
fn outputs_are_mixed_and_told_when_they_are_heard() {
    let mut r = rig(FMT);
    let latencies = Arc::new(Mutex::new(Vec::new()));
    let l = Arc::clone(&latencies);
    let count = AtomicU64::new(0);
    let a = r.users.play(
        Box::new(move |out, latency| {
            l.lock().expect("l").push(latency.as_millis());
            out.fill(1.0 + count.fetch_add(1, Ordering::Relaxed) as f32);
        }),
        quiet(),
    );
    let b = r.users.play(Box::new(|out, _| out.fill(0.5)), quiet());
    let mut heard = Vec::new();
    for i in 0..5_u64 {
        heard.push(r.block(i * 10 * MS, 0.0));
        // The recorder looks 3 ms later. A block is ready already, so what it plays now is heard
        // 30 ms after the block.
        r.pump.turn(|| (i * 10 + 3) * MS).expect("fine");
    }
    assert_eq!(heard, [None, Some(1.5), Some(2.5), Some(3.5), Some(4.5)]);
    assert_eq!(*latencies.lock().expect("l"), [17, 27, 27, 27, 27, 27]);
    r.users.leave(a);
    for i in 5..8 {
        r.block(i * 10 * MS, 0.0);
        r.pump.turn(|| i * 10 * MS).expect("fine");
    }
    assert_eq!(r.block(80 * MS, 0.0), Some(0.5), "one of them left");
    r.users.leave(b);
    for i in 9..11 {
        r.pump.turn(|| i * 10 * MS).expect("fine");
        r.block(i * 10 * MS, 0.0);
    }
    assert_eq!(r.block(110 * MS, 0.0), None, "silence when nobody plays");
}

/// Measured with FlexASIO: it asks for up to four blocks at once and then waits. A few holes
/// show how much it needs, and from then on there are none.
#[test]
fn a_driver_that_takes_blocks_in_bunches_gets_enough_of_them() {
    let mut r = rig(FMT);
    r.users.play(Box::new(|out, _| out.fill(0.5)), quiet());
    let mut holes = Vec::new();
    for i in 0..1_000_u64 {
        let bunch = [1, 4, 2, 1, 3][(i % 5) as usize];
        for _ in 0..bunch {
            if r.block(i, 0.0).is_none() {
                holes.push(i);
            }
        }
        r.pump.turn(|| i).expect("fine");
    }
    assert!(
        holes.len() <= 5 && holes.iter().all(|i| *i < 10),
        "{holes:?}"
    );
    assert_eq!(r.pump.ahead, 4, "and no more delay than it takes");
}

/// Small blocks: enough of them wait, and never more.
#[test]
fn small_blocks_are_played_without_a_hole() {
    let fmt = Format { block: 64, ..FMT };
    let mut r = rig(fmt);
    let count = AtomicU64::new(0);
    r.users.play(
        Box::new(move |out, _| out.fill(count.fetch_add(1, Ordering::Relaxed) as f32)),
        quiet(),
    );
    let mut heard = Vec::new();
    for i in 0..4_000_u64 {
        heard.extend(r.block(i, 0.0));
        // The recorder comes only every sixth block, 8 ms.
        if i % 6 == 0 {
            r.pump.turn(|| i).expect("fine");
        }
    }
    let whole: Vec<f32> = (0..3_999).map(|i| i as f32).collect();
    assert_eq!(heard, whole);
}

#[test]
fn everyone_hears_that_the_driver_is_gone_and_is_let_go() {
    let r = rig(FMT);
    let told = Arc::new(Mutex::new(Vec::new()));
    let state = Arc::new(());
    let tell = |who: &'static str| -> Gone {
        let told = Arc::clone(&told);
        Box::new(move |why| told.lock().expect("told").push(format!("{who}: {why}")))
    };
    let kept = Arc::clone(&state);
    r.users.record(
        Box::new(move |_| {
            let _ = &kept;
        }),
        tell("in"),
    );
    assert!(r.users.records() && !r.users.have_ended());
    assert!(!r.users.want_it_again());
    r.users.start_again();
    assert!(r.users.want_it_again());
    r.users.play(Box::new(|_, _| {}), tell("out"));
    r.users.end("crashed");
    assert!(!r.users.records() && r.users.have_ended());
    assert_eq!(
        Arc::strong_count(&state),
        1,
        "the recording's state is back"
    );
    r.users.record(Box::new(|_| {}), tell("late"));
    assert_eq!(
        *told.lock().expect("told"),
        ["out: crashed", "in: crashed", "late: crashed"]
    );
}

/// Blocks the interface has gone on without are missing where they were lost, at once.
#[test]
fn what_the_driver_lost_is_missing_in_its_place() {
    let mut r = rig(FMT);
    let got = Got::default();
    r.users.record(recorder(&got), quiet());
    r.block(0, 1.0);
    r.driver.lost(5);
    r.block(60 * MS, 2.0);
    assert_eq!(r.pump.turn(|| 60 * MS), Ok(true));
    assert_eq!(*got.lock().expect("got"), [(1.0, 60, 0), (2.0, 0, 2_400)]);
}

/// The driver was held up, or says that it was, and from then on every block is torn.
#[test]
fn a_driver_that_is_out_of_step_after_a_spike_has_to_go() {
    let run = |said: bool, paused: u64| {
        let mut r = rig(FMT);
        let sound = |n: i64| 0.2 * (n as f32 * 0.021).sin() + 0.1 * (n as f32 * 0.0333).sin();
        (0..600_i64).find(|b| {
            if *b == 300 && said {
                r.driver.stumbled();
            }
            let now = *b as u64 * 10 * MS + if *b >= 300 { paused } else { 0 };
            r.driver.block(
                now,
                |_| {},
                |to| {
                    for (i, w) in to.iter().enumerate() {
                        let frame = (i / usize::from(FMT.ins)) as i64;
                        let old = *b >= 300 && frame >= 100;
                        let n = b * 480 + frame - if old { 960 } else { 0 };
                        w.store(sound(n).to_bits(), Ordering::Relaxed);
                    }
                },
            );
            r.pump.turn(|| now) == Err(Wrong::OutOfStep)
        })
    };
    for (said, paused) in [(true, 0), (false, 40 * MS)] {
        assert!(run(said, paused).is_some_and(|b| b < 360), "{said}");
    }
    assert!(
        run(false, 0).is_some_and(|b| b > 480),
        "without a spike later"
    );
}
