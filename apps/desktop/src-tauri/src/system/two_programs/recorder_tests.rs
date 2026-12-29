use super::*;
use crate::system::two_programs::recorder::calls::Owed;

#[test]
fn a_window_gets_time_to_open_but_not_forever() {
    let (life, mut left, t) = (Life::default(), None, Instant::now());
    let mut hangs = |life: &Life, secs| life.hangs(t, &mut left, t + Duration::from_secs(secs));
    assert!(!hangs(&life, 60), "still opening");
    assert!(hangs(&life, 100));
    life.opened.store(true, Ordering::Release);
    assert!(!hangs(&life, 9999));
    life.gone.store(true, Ordering::Release);
    assert!(!hangs(&life, 10_000), "it may take a moment to leave");
    assert!(hangs(&life, 10_010));
}

fn recorder(name: &str) -> Recorder {
    let core = Core::new(&std::env::temp_dir().join(name));
    Recorder {
        engine: Engine::new(&core).unwrap_or_else(|e| panic!("{e}")),
        core: Arc::new(core),
        link: Arc::new(Link::default()),
    }
}

/// It starts, says something that is no message, and is gone: this test program itself.
fn no_window() -> std::io::Result<Command> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("--help");
    Ok(cmd)
}

#[test]
fn without_a_window_it_becomes_one_program_soon() {
    let r = recorder("rr-no-window");
    for program in [no_window, || Err(std::io::ErrorKind::NotFound.into())] {
        let waited = Mutex::new(Vec::new());
        let end = r.keep_windows_open(program, |d| waited.lock().unwrap().push(d));
        assert_eq!(end, End::NoWindow);
        let waited = waited.into_inner().unwrap();
        assert_eq!(waited.len() as u32, GIVE_UP - 1);
        assert!(waited.iter().sum::<Duration>() < Duration::from_secs(12));
    }
    r.say_one_program();
    let g = r.core.engine.lock().unwrap();
    let b = g.state.banners.iter();
    let b = b.filter(|b| b.code == BANNER_ONE_PROGRAM);
    assert_eq!(b.count(), 1);
}

#[test]
fn a_take_that_rolls_is_never_given_up() {
    let r = recorder("rr-no-window-take");
    let engine = &r.core.engine;
    {
        let mut g = engine.lock().unwrap();
        g.allow_offline_record = true;
        let dir = std::env::temp_dir().join(format!("rr-no-window-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        g.set_storage_paths(dir.display().to_string(), None)
            .unwrap();
        g.start_record().unwrap();
    }
    let tried = Mutex::new(Vec::new());
    let end = r.keep_windows_open(no_window, |d| {
        let mut tried = tried.lock().unwrap();
        tried.push(d);
        let mut g = engine.lock().unwrap();
        if tried.len() < 30 {
            assert!(g.is_recording());
        } else if g.is_recording() {
            g.stop_record().unwrap();
        }
    });
    assert_eq!(end, End::NoWindow);
    let tried = tried.into_inner().unwrap();
    assert_eq!(
        tried.len(),
        30,
        "it goes on trying until the take has ended"
    );
    assert_eq!(tried[29], Duration::from_secs(15), "but does not spin");
    assert_eq!(engine.lock().unwrap().state.takes.len(), 1);
}

#[test]
fn a_good_window_makes_up_for_bad_ones() {
    let t = Instant::now();
    let at = |s| t + Duration::from_secs(s);
    let mut f = Failed::default();
    let (none, soon) = (Shown::default(), |s| Shown {
        opened: Some(at(s)),
        done: false,
    });
    for _ in 0..4 {
        assert!(!f.count(&none, t, at(1)));
    }
    assert!(!f.count(&soon(2), t, at(20)), "it was there for 18 s");
    for _ in 0..4 {
        assert!(!f.count(&soon(2), t, at(3)), "gone at once");
    }
    assert!(f.count(&soon(2), t, at(3)));
    let mut hangs = Failed::default();
    assert!(!hangs.count(&none, t, at(90)));
    assert!(hangs.count(&none, t, at(90)), "not five times 90 s");
}

#[test]
fn a_command_that_ends_without_an_answer_is_refused() {
    let out = Arc::new(Outbox::default());
    let owed = Owed {
        to: Some(Arc::clone(&out)),
        id: 9,
        cmd: "set_bridges".into(),
    };
    // This is what is left of a command that runs beside the window's thread and fails.
    let task = tauri::async_runtime::spawn(async move {
        let _owed = owed;
        std::panic::resume_unwind(Box::new("a fault"));
    });
    assert!(tauri::async_runtime::block_on(task).is_err());
    out.close();
    let mut pipe = Vec::new();
    out.pour(&mut pipe);
    let Ok(Some(f)) = wire::read(&mut &pipe[..]) else {
        panic!("the key on the page waits for ever")
    };
    assert!(matches!(
        f.head,
        Head::Answer {
            id: 9,
            ok: false,
            ..
        }
    ));
}

#[test]
fn a_command_is_done_without_a_window() {
    let core = Core::new(&std::env::temp_dir().join("rr-two-programs"));
    let engine = Engine::new(&core).unwrap_or_else(|e| panic!("{e}"));
    let out = Arc::new(Outbox::default());
    let ask = |cmd: &str, body: &str| {
        let call = Call {
            id: 5,
            cmd: cmd.into(),
            headers: vec![("x-a".into(), "b".into())],
            raw: false,
            body: body.into(),
        };
        engine.call(&out, call);
    };
    ask("set_pre_roll_secs", r#"{"secs":7}"#);
    ask("set_pre_roll_secs", r#"{"secs":"many"}"#);
    ask("no_such_command", "{}");
    ask("set_pre_roll_secs", "{");
    out.close();
    let mut pipe = Vec::new();
    out.pour(&mut pipe);
    let mut from = &pipe[..];
    let mut got = Vec::new();
    while let Ok(Some(f)) = wire::read(&mut from) {
        let Head::Answer { id: 5, ok, .. } = f.head else {
            panic!("{:?}", f.head)
        };
        got.push((ok, String::from_utf8_lossy(&f.body).into_owned()));
    }
    assert_eq!(got.len(), 4, "every call gets an answer: {got:?}");
    assert_eq!(got[0], (true, "7".to_owned()));
    assert!(got[1..].iter().all(|(ok, _)| !ok), "{got:?}");
    assert!(core.engine.lock().is_ok_and(|g| g.state.pre_roll_secs == 7));
}
