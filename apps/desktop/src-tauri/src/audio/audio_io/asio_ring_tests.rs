use super::*;
use std::sync::Arc;

/// Plain memory in place of the shared one. Both sides hold it.
#[derive(Clone)]
pub struct Plain(Arc<Vec<AtomicU32>>);

impl Words for Plain {
    fn words(&self) -> &[AtomicU32] {
        &self.0
    }
}

pub fn plain(fmt: &Format) -> Plain {
    Plain(Arc::new(
        (0..fmt.words()).map(|_| AtomicU32::new(0)).collect(),
    ))
}

pub const FMT: Format = Format {
    ins: 3,
    outs: 2,
    rate: 48_000,
    block: 480,
};

fn both(fmt: Format) -> (Plain, DriverEnd<Plain>, RecorderEnd<Plain>) {
    let mem = plain(&fmt);
    let d = DriverEnd::new(mem.clone(), fmt).expect("driver");
    let r = RecorderEnd::new(mem.clone(), fmt).expect("recorder");
    (mem, d, r)
}

/// The driver hands over block `n`; every sample says which it is.
fn hand_over(d: &mut DriverEnd<Plain>, n: u32) -> Option<Vec<f32>> {
    let mut heard = None;
    d.block(
        u64::from(n) * 10_000_000 + (5 << 32),
        |out| {
            heard = out.map(|o| {
                let v = o.iter().map(|w| f32::from_bits(w.load(Ordering::Relaxed)));
                v.collect()
            });
        },
        |to| {
            for (i, w) in to.iter().enumerate() {
                w.store(
                    (n as f32 * 10_000.0 + i as f32).to_bits(),
                    Ordering::Relaxed,
                );
            }
        },
    );
    heard
}

fn check(got: &[f32], n: u32) {
    let ok = |(i, s): (usize, &f32)| *s == n as f32 * 10_000.0 + i as f32;
    assert!(got.iter().enumerate().all(ok), "block {n}");
}

#[test]
fn every_block_comes_through_in_order_and_a_full_ring_says_how_much_is_missing() {
    let (_, mut d, mut r) = both(FMT);
    let mut buf = vec![0.0; FMT.in_len()];
    let slots = FMT.in_slots();
    assert!(slots >= 1_000, "ten seconds of 10 ms");
    let many = Format {
        ins: 128,
        rate: 192_000,
        ..FMT
    };
    assert!((800..1_600).contains(&many.in_slots()), "two are enough");
    assert_eq!(r.take(&mut buf), Ok(None));
    // The recorder is held up: 7 blocks more than there is room for.
    for n in 0..slots + 7 {
        hand_over(&mut d, n);
    }
    for n in 0..slots {
        let a = r.take(&mut buf).expect("fine").expect("there");
        assert_eq!((a.skipped, a.time >> 32 >= 5), (0, true));
        check(&buf, n);
    }
    assert_eq!(r.take(&mut buf), Ok(None));
    hand_over(&mut d, slots + 7);
    hand_over(&mut d, slots + 8);
    assert_eq!(r.newest().expect("fine").expect("there").skipped, 7);
    assert_eq!(r.take(&mut buf).expect("fine").expect("there").skipped, 7);
    check(&buf, slots + 7);
    assert_eq!(r.take(&mut buf).expect("fine").expect("there").skipped, 0);
    check(&buf, slots + 8);
}

#[test]
fn output_is_played_once_in_order_and_silence_when_there_is_none() {
    let (_, mut d, mut r) = both(FMT);
    let mut buf = vec![0.0; FMT.in_len()];
    assert_eq!(hand_over(&mut d, 0), None);
    for v in 1..=3 {
        r.put(&vec![v as f32; FMT.out_len()]);
    }
    let first = r.take(&mut buf).expect("fine").expect("there");
    assert_eq!(r.queued(&first), Ok(3));
    for v in 1..=3 {
        assert_eq!(hand_over(&mut d, v), Some(vec![v as f32; FMT.out_len()]));
        let seen = r.newest().expect("fine").expect("there");
        assert_eq!(r.queued(&seen), Ok(3 - v));
    }
    assert_eq!(hand_over(&mut d, 4), None);
}

#[test]
fn the_counters_may_run_over() {
    let (mem, mut d, mut r) = both(FMT);
    let near = u32::MAX - 3;
    (d.written, d.number, d.played) = (near, near, near);
    (r.read, r.next, r.out_written) = (near, near, near);
    for i in [IN_WRITTEN, IN_READ, OUT_WRITTEN, OUT_PLAYED] {
        mem.words()[i].store(near, Ordering::Relaxed);
    }
    let mut buf = vec![0.0; FMT.in_len()];
    for n in 0..10 {
        r.put(&vec![n as f32; FMT.out_len()]);
        assert_eq!(hand_over(&mut d, n), Some(vec![n as f32; FMT.out_len()]));
        let a = r.take(&mut buf).expect("fine").expect("there");
        assert_eq!((a.skipped, r.queued(&a)), (0, Ok(0)));
        check(&buf, n);
    }
}

/// A driver that wrote over everything must not take the recorder with it.
#[test]
fn rubbish_is_noticed_and_never_read_outside() {
    let mut seed = 1_u32;
    let mut noticed = 0;
    for _ in 0..200 {
        let (mem, mut d, mut r) = both(FMT);
        hand_over(&mut d, 0);
        for w in mem.words() {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            w.store(seed, Ordering::Relaxed);
        }
        let mut buf = vec![0.0; FMT.in_len()];
        let broken = (0..500).any(|_| match r.newest() {
            Ok(Some(a)) => r.queued(&a).is_err() || r.take(&mut buf).is_err(),
            Ok(None) => false,
            Err(Broken) => true,
        });
        noticed += u32::from(broken);
    }
    assert_eq!(noticed, 200);
}

#[test]
fn a_format_no_card_has_is_refused() {
    let with = |f: fn(&mut Format)| {
        let mut x = FMT;
        f(&mut x);
        x.is_sane()
    };
    assert!(FMT.is_sane());
    assert!(!with(|f| f.block = 0) && !with(|f| f.rate = 0) && !with(|f| f.ins = 9_999));
    assert!(!with(|f| (f.ins, f.outs) = (0, 0)));
    for (rate, block) in [
        (192_000, 16),
        (44_100, 2_048),
        (48_000, 32_768),
        (96_000, 7),
    ] {
        let fmt = Format { rate, block, ..FMT };
        assert_eq!(plain(&fmt).words().len(), fmt.words());
        let (_, mut d, mut r) = both(fmt);
        let mut buf = vec![0.0; fmt.in_len()];
        for n in 0..3 * fmt.in_slots() {
            hand_over(&mut d, n % 100);
            assert_eq!(r.take(&mut buf).expect("fine").expect("there").skipped, 0);
            check(&buf, n % 100);
        }
    }
}

/// Two real threads: whatever the timing, nothing is torn, doubled or out of order.
#[test]
fn two_sides_at_full_speed() {
    let fmt = Format { block: 16, ..FMT };
    let (_, mut d, mut r) = both(fmt);
    let writer = std::thread::spawn(move || {
        for n in 0..200_000_u32 {
            d.block(
                u64::from(n),
                |_| {},
                |to| {
                    to.iter()
                        .for_each(|w| w.store((n as f32).to_bits(), Ordering::Relaxed))
                },
            );
        }
    });
    let mut buf = vec![0.0; fmt.in_len()];
    let mut next = 0_u32;
    while next < 200_000 {
        let Some(a) = r.take(&mut buf).expect("never broken") else {
            if writer.is_finished() && r.newest() == Ok(None) {
                break; // the last blocks may have found no room
            }
            continue;
        };
        next += a.skipped;
        assert_eq!(a.time, u64::from(next));
        assert!(buf.iter().all(|s| *s == next as f32), "torn at {next}");
        next += 1;
    }
    writer.join().expect("writer");
}
