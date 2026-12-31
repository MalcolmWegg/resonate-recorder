use super::*;
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// 4 channels at 48 kHz in blocks of 10 ms, and the stock is there.
fn stocked() -> Blocks {
    let mut b = Blocks::new(4, 48_000);
    assert_eq!(
        b.at_once(),
        48_000,
        "a quarter of a second until it is known"
    );
    (0..LEARN_FROM).for_each(|_| b.learn(480));
    assert_eq!((b.at_once(), b.ready), (512 * 4, 937));
    wait_for(&mut b, 937);
    b
}

fn wait_for(b: &mut Blocks, free: usize) {
    let begun = Instant::now();
    while b.free.len() < free {
        assert!(
            begun.elapsed() < Duration::from_secs(20),
            "{}",
            b.free.len()
        );
        std::thread::sleep(Duration::from_millis(1));
        b.look();
    }
}

fn places(b: &Blocks) -> HashSet<*const f32> {
    b.free.iter().map(|b| b.as_ptr()).collect()
}

#[test]
fn the_same_memory_is_used_again_and_again() {
    let mut b = stocked();
    let known = places(&b);
    let mut with_a_drive = VecDeque::new();
    for n in 0..5_000 {
        let sound = [n as f32; 480 * 4];
        let block = b.with(&sound);
        b.lend(&block);
        assert!(known.contains(&block.as_ptr()), "block {n} is new memory");
        with_a_drive.push_back((n, block));
        // The drive is two seconds behind.
        if with_a_drive.len() > 200 {
            let (n, block) = with_a_drive.pop_front().expect("there");
            assert!(block.len() == 480 * 4 && block.iter().all(|s| *s == n as f32));
        }
    }
    assert_eq!(b.ordered, 0);
}

/// Nothing is written into a block while anyone still has it, and a drive that is far behind
/// gets more blocks, which go away again afterwards.
#[test]
fn a_drive_that_is_far_behind_loses_nothing() {
    let mut b = stocked();
    let mut held = Vec::new();
    for n in 0..4_000 {
        let block = b.with(&[n as f32; 480 * 4]);
        b.lend(&block);
        held.push(block);
    }
    for (n, block) in held.iter().enumerate() {
        assert!(block.iter().all(|s| *s == n as f32), "block {n}");
    }
    drop(held);
    let begun = Instant::now();
    while !b.lent.is_empty() || b.free.len() > 2 * b.ready {
        assert!(
            begun.elapsed() < Duration::from_secs(20),
            "{}",
            b.free.len()
        );
        std::thread::sleep(Duration::from_millis(1));
        b.look();
    }
}

/// The tape hangs with what it has, for ever. Everybody else goes on, and so does the memory.
#[test]
fn a_drive_that_hangs_keeps_only_what_it_has() {
    let mut b = stocked();
    let sound = [0.5; 480 * 4];
    let mut stuck = Vec::new();
    let mut most = 0;
    for n in 0..100_000 {
        let block = b.with(&sound);
        b.lend(&block);
        if n < 2_000 {
            stuck.push(block);
        }
        let heard = b.with(&sound);
        b.lend(&heard);
        most = most.max(b.free.len() + b.lent.len() + b.ordered);
    }
    assert!(most < 2_000 + 2 * b.ready + 1_000, "{most} blocks");
}

/// Now and then two blocks of the driver come together. They are not what the size is made for.
#[test]
fn blocks_are_as_large_as_what_usually_comes() {
    let mut b = Blocks::new(64, 48_000);
    (0..LEARN_FROM).for_each(|n| b.learn(if n % 7 == 0 { 1_024 } else { 512 }));
    assert_eq!(b.at_once(), 64 * 512);
}

#[test]
fn more_than_a_block_has_room_for_and_no_helper_work_too() {
    let mut b = stocked();
    let long = vec![0.5; 30_000];
    let block = b.with(&long);
    b.lend(&block);
    assert_eq!(*block, long);

    fast_thread::NO_ROOM.set(true);
    let mut b = Blocks::new(2, 48_000);
    fast_thread::NO_ROOM.set(false);
    (0..LEARN_FROM).for_each(|_| b.learn(64));
    let first = b.with(&[1.0; 128]);
    b.lend(&first);
    let place = first.as_ptr();
    drop(first);
    assert_eq!(
        b.with(&[2.0; 100]).as_ptr(),
        place,
        "its own ones are used again"
    );
}

#[test]
fn the_stock_is_never_huge() {
    for (ch, rate, frames) in [(1, 48_000, 16), (64, 96_000, 128), (64, 192_000, 48_000)] {
        let mut b = Blocks::new(ch, rate);
        b.orders = None;
        (0..LEARN_FROM).for_each(|_| b.learn(frames));
        assert_eq!(b.size % ch, 0);
        assert!(b.ready <= READY_BLOCKS && b.ready * b.size <= READY_SAMPLES);
        assert!(
            b.ready * b.size >= 2 * ch * rate as usize / 2,
            "{ch} {rate}"
        );
    }
}
