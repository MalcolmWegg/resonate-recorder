use super::*;

type Shared = Arc<Mutex<DesktopEngine>>;

fn engine() -> Shared {
    Arc::new(Mutex::new(DesktopEngine::with_folders(None, None)))
}

/// Hold the engine and fail.
fn fault(engine: &Shared) {
    let _held = lock(engine);
    std::panic::resume_unwind(Box::new("a fault"));
}

fn is_told(engine: &Shared) -> bool {
    let g = lock(engine);
    let told = g.state.banners.iter();
    told.filter(|b| b.code == stay_alive::BANNER_FAILED_INSIDE)
        .count()
        == 1
}

#[test]
fn a_tick_that_always_fails_leaves_the_keys_alone() {
    let engine = engine();
    let mut meters = Meters::default();
    let (mut ticks, began) = (0, Instant::now());
    while began.elapsed() < Duration::from_millis(1500) {
        meters.look(&engine, |e| {
            ticks += 1;
            fault(e);
        });
        assert!(engine.lock().is_ok(), "STOP would be refused");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!((2..=6).contains(&ticks), "{ticks} ticks in 1.5 s");
    assert!(is_told(&engine));

    // While the ticks rest, somebody else fails. That is put right at the next look.
    lock(&engine).clear_banner(stay_alive::BANNER_FAILED_INSIDE);
    let other = Arc::clone(&engine);
    assert!(std::thread::spawn(move || fault(&other)).join().is_err());
    assert!(engine.lock().is_err());
    meters.look(&engine, |_| {});
    assert!(engine.lock().is_ok() && is_told(&engine));
}

#[test]
fn the_ticks_go_on_after_one_has_failed() {
    let engine = engine();
    let mut meters = Meters::default();
    meters.look(&engine, fault);
    let (mut good, began) = (0, Instant::now());
    while good < 20 && began.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(1));
        meters.look(&engine, |e| {
            tick(e);
            good += 1;
        });
    }
    assert_eq!(good, 20);
}

#[test]
fn the_keys_of_the_outputs_come_back_too() {
    let engine = engine();
    let mixer = Arc::clone(&lock(&engine).audio_out.mixer);
    let failed = std::thread::spawn(move || {
        let _held = mixer.lock();
        std::panic::resume_unwind(Box::new("a fault"));
    });
    assert!(failed.join().is_err());
    assert!(lock(&engine).audio_out.mixer.lock().is_err());
    tick(&engine);
    assert!(lock(&engine).audio_out.mixer.lock().is_ok());
}
