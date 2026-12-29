use std::process::Command;

use super::*;

/// Set in the program that is to fail on purpose. Where it writes.
const FAIL_IN: &str = "RR_TEST_FAIL_IN";

fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rr-errors-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn text(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap_or_default()
}

fn start_log(dir: &Path, strict: fn() -> bool) -> Log {
    Log::start(dir, "test", strict).expect("thread")
}

fn a_note(text: &str, why: Option<&str>) -> Line {
    Line::Note {
        at: OffsetDateTime::now_utc(),
        text: text.into(),
        why: why.map(Into::into),
    }
}

extern "C" fn called_by_the_system() {
    let scene = "SECRET";
    assert!(scene.is_empty(), "the scene `{scene}` cannot be cut");
}

/// Not a test of its own: the next one starts it as another program, because it ends that.
#[test]
fn fails_on_purpose() {
    let Some(dir) = std::env::var_os(FAIL_IN) else {
        return;
    };
    install(Path::new(&dir), "recorder");
    let spinning = std::thread::Builder::new().name("spinning".into());
    let spinning = spinning.spawn(|| {
        for _ in 0..500 {
            let _ = stay_alive::caught(|| panic!("again"));
        }
        let _ = stay_alive::handled(|| panic!("INT. SECRET HOUSE"));
    });
    assert!(spinning.is_ok_and(|t| t.join().is_ok()));
    called_by_the_system();
}

#[test]
fn a_panic_that_ends_the_program_is_in_the_file() {
    let dir = folder("panic");
    let (_, here) = module_path!().split_once("::").expect("in the crate");
    let ended = Command::new(std::env::current_exe().expect("exe"))
        .args(["--exact", &format!("{here}::fails_on_purpose")])
        .env(FAIL_IN, &dir)
        .output()
        .expect("started");
    assert!(!ended.status.success());
    let log = text(&dir, FILE);
    let heads: Vec<&str> = log.lines().filter(|l| l.contains("PANIC")).collect();
    let of = |thread: &str| {
        let who = format!("PANIC in thread {thread}");
        heads.iter().filter(|h| h.contains(&who)).count()
    };
    // 500 faults in a row, and the one that was no surprise.
    assert_eq!(of("spinning"), 3 + 1, "{log}");
    let last = heads
        .iter()
        .find(|h| h.contains("cannot be cut") || h.contains("the scene"));
    let last = last.expect("the panic that ended it");
    assert!(last.contains("[recorder ") && last.contains("error_log_tests.rs:"));
    assert!(!log.contains("SECRET"), "{log}");
    assert!(log.contains("trace of the fault") && log.contains("called_by_the_system"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn only_a_fault_that_ends_the_program_waits_for_the_disk() {
    assert!(ends_the_program("main", Some("a fault")));
    assert!(ends_the_program(
        "rr-sound",
        Some("panic in a function that cannot unwind")
    ));
    assert!(!ends_the_program("rr-sound", Some("a fault")));
    let caught = stay_alive::caught(|| ends_the_program("main", None));
    assert_eq!(caught, Some(false));
}

#[test]
fn a_full_file_is_put_aside_once_and_two_programs_share_it() {
    let dir = folder("two");
    let (a, b) = (start_log(&dir, || false), start_log(&dir, || false));
    let long = "x".repeat(2_000);
    let send = |log: &Log, name: &str| {
        for n in 0..300 {
            log.leave(a_note(&format!("{name}{n} {long} end"), None));
            if n % 50 == 0 {
                log.finish(Duration::from_secs(20));
            }
        }
        log.finish(Duration::from_secs(20));
    };
    std::thread::scope(|s| {
        s.spawn(|| send(&a, "a"));
        s.spawn(|| send(&b, "b"));
    });
    let (new, old) = (text(&dir, FILE), text(&dir, OLDER));
    // Each looks at the size before it writes, so the last line of the other may come on top.
    let most = MOST_BYTES as usize + 2 * long.len();
    assert!(new.len() <= most && old.len() <= most);
    assert!(!old.is_empty() && !new.is_empty());
    let all = old + &new;
    // 1.2 MB in all: none may be missing or torn.
    for name in ["a", "b"] {
        for n in 0..300 {
            let whole = format!("] {name}{n} {long} end\n");
            assert!(all.contains(&whole), "{name}{n} is missing");
        }
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_disk_that_hangs_holds_up_nobody() {
    fn hangs() -> bool {
        std::thread::sleep(Duration::from_secs(3));
        false
    }
    let dir = folder("slow");
    let log = start_log(&dir, hangs);
    let began = Instant::now();
    for _ in 0..MOST_WAITING * 3 {
        log.leave(a_note("a line", None));
    }
    assert!(began.elapsed() < Duration::from_millis(500));
    assert!(log.lost.load(Ordering::Relaxed) > 0);
    log.finish(Duration::from_millis(400));
    assert!(
        began.elapsed() < Duration::from_secs(2),
        "it waits without end"
    );
}

#[test]
fn a_folder_that_cannot_be_written_is_no_fault() {
    let dir = folder("none");
    fs::write(&dir, "in the way").expect("file");
    let log = start_log(&dir, || false);
    log.leave(a_note("a line", None));
    log.finish(Duration::from_secs(5));
    assert!(dir.is_file());
    let _ = fs::remove_file(&dir);
}

#[test]
fn strict_nda_leaves_out_what_others_say() {
    let dir = folder("nda");
    let log = start_log(&dir, || true);
    log.leave(a_note("could not save", Some("disk full")));
    log.finish(Duration::from_secs(5));
    let all = text(&dir, FILE);
    assert!(all.contains("could not save") && !all.contains("disk full"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn names_do_not_get_through() {
    let kept = |t: &str| without_names(t);
    for whole in [
        "No such file or directory (os error 2)",
        "called `Option::unwrap()` on a `None` value",
        "the device doesn't answer",
        "index out of bounds: the len is 3 but the index is 7",
    ] {
        assert_eq!(kept(whole), whole);
    }
    for (text, rest) in [
        (
            "byte index 3 is not a char boundary; it is inside 'é' (bytes 2..4) of `SECRET é`",
            "byte index 3 is not a char boundary; it is inside [left out]",
        ),
        (
            r#"called `Result::unwrap()` on an `Err` value: "SECRET""#,
            "called `Result::unwrap()` on an `Err` value: [left out]",
        ),
        (
            "cannot write /media/SECRET/a b: full",
            "cannot write [left out]",
        ),
        (r"cannot write D:\SECRET SHOW", "cannot write [left out]"),
        ("15_T01.WAV is gone", "[left out]"),
        ("failed\n  left: SECRET", "failed[left out]"),
    ] {
        assert_eq!(kept(text), rest);
    }
    assert!(kept(&"é".repeat(900)).len() < 450);
}

#[test]
fn a_fault_in_the_window_keeps_its_place_on_one_line() {
    let said = "METERS: TypeError: x is not a function at index-a1.js:3:77\nmore";
    let line = window_line(said, false);
    assert!(line.contains("index-a1.js:3:77 more"), "{line}");
    assert!(window_line(&"é".repeat(5_000), false).len() < 450);
    assert_eq!(window_line(said, true), "a fault in the window");
}

#[test]
fn the_reason_never_waits_for_an_older_trace() {
    let (lines, waiting) = sync_channel(MOST_WAITING);
    for n in 0..MOST_TRACES + 4 {
        let fault = Fault {
            at: OffsetDateTime::now_utc(),
            thread: format!("t{n}"),
            place: "here".into(),
            said: None,
            trace: Backtrace::force_capture(),
        };
        assert!(lines.try_send(Line::Fault(Box::new(fault))).is_ok());
    }
    let (done, _wait) = sync_channel(1);
    assert!(lines.try_send(Line::Written(done)).is_ok());
    drop(lines);
    let dir = folder("order");
    let mut writer = Writer {
        dir: dir.clone(),
        who: "recorder",
        strict: || false,
        lost: Box::leak(Box::default()),
        begun: false,
        traces: Vec::new(),
    };
    writer.run(&waiting);
    let log = text(&dir, FILE);
    let last = log.rfind("PANIC in thread").expect("a fault");
    let trace = log.find("trace of the fault").expect("a trace");
    assert!(last < trace, "{log}");
    assert_eq!(log.matches("PANIC in thread").count(), MOST_TRACES + 4);
    assert_eq!(log.matches("trace of the fault").count(), MOST_TRACES);
    let _ = fs::remove_dir_all(&dir);
}
