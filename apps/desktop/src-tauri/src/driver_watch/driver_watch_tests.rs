use super::*;
use rr_diagnostics::DriverBlocks;
use std::ffi::OsString;
use std::path::PathBuf;

/// `STOP` is shared by all measurements.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rr stutter {tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("folder");
    dir
}

fn report(longest_us: u64) -> DriverReport {
    DriverReport {
        secs: 60,
        events: 100,
        events_lost: 0,
        drivers: vec![
            DriverBlocks {
                driver: "Netwtw10.sys".into(),
                longest_us,
                over_limit: 4,
                count: 50,
            },
            DriverBlocks {
                driver: "ntoskrnl.exe".into(),
                longest_us: 90,
                over_limit: 0,
                count: 50,
            },
        ],
    }
}

struct Fake(std::thread::JoinHandle<()>);
impl Helper for Fake {
    fn has_ended(&self) -> Option<bool> {
        Some(self.0.is_finished())
    }
}

/// Answers when it is asked to stop, or at once.
fn fake(order: &Order, at_once: bool) -> Result<Fake, String> {
    let there = Exchange::open(&order.folder).expect("a folder of this kind");
    Ok(Fake(std::thread::spawn(move || {
        while !at_once && !there.should_stop() {
            std::thread::sleep(Duration::from_millis(5));
        }
        there.answer(Ok(report(1_800))).expect("written");
    })))
}

fn left_in(dir: &Path) -> usize {
    std::fs::read_dir(dir).expect("folder").count()
}

#[test]
fn the_result_comes_back_and_nothing_stays_behind() {
    let _one = ONE_AT_A_TIME.lock();
    let dir = folder("back");
    let _turn = Turn::take().expect("free");
    let engine = Mutex::new(DesktopEngine::new());
    let mut begun = false;
    let got = measure(&engine, &dir, PATIENCE, |o| fake(o, true), || begun = true);
    assert_eq!(got, Ok(report(1_800)));
    assert!(begun);
    assert_eq!(left_in(&dir), 0);
    assert!(Turn::take().is_none(), "one at a time");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn no_from_windows_ends_it() {
    let _one = ONE_AT_A_TIME.lock();
    let dir = folder("no");
    let engine = Mutex::new(DesktopEngine::new());
    let got = measure(
        &engine,
        &dir,
        PATIENCE,
        |_| Err::<Fake, _>("no permission".into()),
        || panic!("it did not start"),
    );
    assert_eq!(got, Err("no permission".into()));
    assert_eq!(left_in(&dir), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_take_stops_the_measurement_and_does_not_wait_for_it() {
    let _one = ONE_AT_A_TIME.lock();
    let _turn = Turn::take().expect("free");
    let dir = folder("take");
    let mut e = DesktopEngine::new();
    e.set_storage_paths(dir.join("takes").display().to_string(), None)
        .expect("folder");
    e.allow_offline_record = true;
    assert_eq!(in_the_way(&e), None);
    let engine = Mutex::new(e);
    let parent = dir.join("t");
    std::fs::create_dir(&parent).expect("folder");
    let begun = Instant::now();
    let got = measure(
        &engine,
        &parent,
        PATIENCE,
        |o| fake(o, false),
        || {
            let mut e = engine.lock().expect("engine");
            assert!(e.start_record().is_ok());
        },
    );
    assert!(begun.elapsed() < Duration::from_secs(5));
    assert_eq!(got, Err("Stopped. Not while recording".into()));
    assert_eq!(left_in(&parent), 0);
    let mut e = engine.into_inner().expect("engine");
    assert!(e.is_recording(), "the take goes on");
    assert!(e.stop_record().is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stop_gives_what_was_measured_so_far() {
    let _one = ONE_AT_A_TIME.lock();
    let _turn = Turn::take().expect("free");
    let dir = folder("stop");
    let engine = Mutex::new(DesktopEngine::new());
    let got = measure(
        &engine,
        &dir,
        PATIENCE,
        |o| fake(o, false),
        stop_measuring_drivers,
    );
    assert_eq!(got, Ok(report(1_800)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_helper_that_dies_or_writes_rubbish_is_an_error() {
    let _one = ONE_AT_A_TIME.lock();
    let dir = folder("rubbish");
    let engine = Mutex::new(DesktopEngine::new());
    for text in [
        None,
        Some(String::new()),
        Some("{\"measured\":{}}".to_owned()),
        Some(" ".repeat(20_000)),
    ] {
        let got = measure(
            &engine,
            &dir,
            PATIENCE,
            |o| {
                if let Some(t) = &text {
                    std::fs::write(o.folder.join("result.json"), t).expect("write");
                }
                Ok(Fake(std::thread::spawn(|| ())))
            },
            || (),
        );
        assert!(got.is_err(), "{got:?}");
    }
    assert_eq!(left_in(&dir), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_helper_writes_one_new_file_in_a_folder_of_its_kind_only() {
    let dir = folder("kind");
    assert!(Exchange::open(&dir).is_none());
    let short = dir.join("rr-dpc-12");
    std::fs::create_dir(&short).expect("folder");
    assert!(Exchange::open(&short).is_none());
    assert!(Exchange::open(&dir.join(format!("rr-dpc-{}", "a".repeat(32)))).is_none());

    let app = Exchange::create(&dir).expect("made");
    let helper = Exchange::open(app.folder()).expect("opened");
    assert!(!helper.should_stop());
    helper.answer(Err("one".into())).expect("written");
    assert!(
        helper.answer(Err("two".into())).is_err(),
        "never overwrites"
    );
    assert_eq!(app.read(), Ok(Err("one".into())));
    app.ask_to_stop();
    assert!(helper.should_stop());
    app.remove();
    assert!(helper.should_stop(), "the app has given up");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_order_survives_the_command_line() {
    let order = Order {
        app: 4711,
        secs: 60,
        folder: PathBuf::from("C:\\Users\\Jo Doe\\AppData\\Local\\Temp\\rr-dpc-0"),
    };
    let mut args = exchange::split(&order.write()).into_iter();
    assert_eq!(args.next(), Some(OsString::from(exchange::FLAG)));
    assert_eq!(Order::read(args), Some(order));
    assert_eq!(
        Order::read(["x", "60", "a"].map(OsString::from).into_iter()),
        None
    );
}

#[test]
fn only_long_blocks_are_shown() {
    let v = verdict(report(1_800));
    assert_eq!(v.culprits.len(), 1);
    assert_eq!(v.culprits[0].whose, "Wi-Fi");
    assert_eq!((v.longest_us, v.culprits[0].over_limit), (1_800, 4));
    let v = verdict(report(200));
    assert!(v.culprits.is_empty());
    assert_eq!(v.longest_us, 200);
}

#[test]
fn never_while_something_is_recorded() {
    let mut e = DesktopEngine::new();
    assert_eq!(in_the_way(&e), None);
    e.always_record.config.enabled = true;
    assert!(in_the_way(&e).is_some());
}
