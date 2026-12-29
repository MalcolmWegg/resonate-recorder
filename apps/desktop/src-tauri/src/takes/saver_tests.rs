use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use super::Saver;

#[test]
fn a_save_that_fails_badly_is_told_and_the_next_ones_are_done() {
    static FAILED: AtomicU32 = AtomicU32::new(0);
    let saver = Saver::start(|| {
        FAILED.fetch_add(1, Ordering::SeqCst);
    });
    let (tx, done) = mpsc::channel();
    for n in 0..6 {
        let tx = tx.clone();
        saver.give(move || {
            if n % 2 == 0 {
                std::panic::resume_unwind(Box::new("a fault"));
            }
            let _ = tx.send(n);
        });
    }
    drop(tx);
    let wait = Duration::from_secs(5);
    let saved: Vec<i32> = std::iter::from_fn(|| done.recv_timeout(wait).ok()).collect();
    assert_eq!(saved, [1, 3, 5]);
    assert_eq!(FAILED.load(Ordering::SeqCst), 3);
}

#[test]
fn without_a_thread_to_save_with_it_is_still_saved() {
    static FAILED: AtomicU32 = AtomicU32::new(0);
    let (jobs, nobody) = mpsc::channel();
    drop(nobody);
    let saver = Saver {
        jobs: std::sync::Mutex::new(jobs),
        failed: || {
            FAILED.fetch_add(1, Ordering::SeqCst);
        },
    };
    let (tx, done) = mpsc::channel();
    saver.give(|| std::panic::resume_unwind(Box::new("a fault")));
    saver.give(move || {
        let _ = tx.send(());
    });
    assert!(done.try_recv().is_ok());
    assert_eq!(FAILED.load(Ordering::SeqCst), 1);
}
