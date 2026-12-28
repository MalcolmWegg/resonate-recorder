use std::sync::mpsc;

use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponse, InvokeResponseBody};
use tauri::test::{mock_builder, mock_context, noop_assets, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::{State, Url, WebviewUrl, WebviewWindowBuilder};

use super::*;

fn engine() -> Shared {
    Arc::new(Mutex::new(DesktopEngine::with_folders(None, None)))
}

fn is_told(engine: &Shared) -> bool {
    let g = lock(engine);
    g.state
        .banners
        .iter()
        .any(|b| b.code == BANNER_FAILED_INSIDE)
}

fn fault() {
    std::panic::resume_unwind(Box::new("a fault"));
}

#[tauri::command]
fn fails_with_the_engine(engine: State<'_, SharedEngine>) -> Result<u32, String> {
    let _held = lock(&engine.0);
    fault();
    Ok(1)
}

#[tauri::command]
fn works(engine: State<'_, SharedEngine>) -> Result<u32, String> {
    engine.0.lock().map(|_| 7).map_err(|e| e.to_string())
}

#[test]
fn a_command_that_fails_badly_gets_an_answer_and_the_next_one_works() {
    let engine = engine();
    let app = mock_builder()
        .manage(SharedEngine(Arc::clone(&engine)))
        .invoke_handler(guarded(tauri::generate_handler![
            fails_with_the_engine,
            works
        ]))
        .build(mock_context(noop_assets()))
        .expect("app");
    let page = WebviewWindowBuilder::new(&app, "main", WebviewUrl::default())
        .build()
        .expect("page");
    let url = if cfg!(windows) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };
    let ask = |cmd: &str| {
        let request = InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: Url::parse(url).expect("url"),
            body: InvokeBody::default(),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_owned(),
        };
        let (tx, answer) = mpsc::channel();
        let page: tauri::Webview<_> = page.as_ref().clone();
        page.on_message(
            request,
            Box::new(move |_, _, response, _, _| drop(tx.send(response))),
        );
        match answer.recv_timeout(Duration::from_secs(5)) {
            Ok(InvokeResponse::Ok(InvokeResponseBody::Json(s))) => Ok(s),
            Ok(InvokeResponse::Err(e)) => Err(e.0.to_string()),
            _ => panic!("no answer to {cmd}"),
        }
    };
    for _ in 0..3 {
        let why = ask("fails_with_the_engine").expect_err("it cannot work");
        assert!(why.contains("failed inside the app"), "{why}");
        assert_eq!(ask("works"), Ok("7".to_owned()));
    }
    assert!(is_told(&engine));
}

#[test]
fn a_watcher_outlives_its_own_faults_and_those_of_others() {
    let engine = engine();
    let (tx, rounds) = mpsc::channel();
    let mut round = 0;
    keep_doing("test-watch", Arc::clone(&engine), move |engine| {
        round += 1;
        let _held = lock(engine);
        let _ = tx.send(round);
        match round {
            1 | 3 => fault(),
            6 => return ControlFlow::Break(()),
            _ => {}
        }
        ControlFlow::Continue(())
    });
    let wait = Duration::from_secs(5);
    let seen: Vec<i32> = std::iter::from_fn(|| rounds.recv_timeout(wait).ok()).collect();
    assert_eq!(seen, [1, 2, 3, 4, 5, 6]);
    assert!(engine.lock().is_ok() && is_told(&engine));
}

#[test]
fn a_round_that_always_fails_does_not_spin() {
    let (engine, mut rounds) = (engine(), Rounds::default());
    assert_eq!(rounds.rest(), Duration::ZERO);
    let mut last = Duration::ZERO;
    for _ in 0..40 {
        assert!(rounds.run(&engine, fault).is_none());
        let rest = rounds.rest();
        assert!(rest <= LONGEST_REST && rest + Duration::from_millis(50) > last);
        last = rest;
    }
    assert!(last > LONGEST_REST / 2);
}

#[test]
fn work_that_may_fail_is_marked_only_while_it_runs() {
    assert!(!is_handled());
    assert_eq!(handled(is_handled), Some(true));
    assert!(handled(fault).is_none());
    assert!(!is_handled());
}
