//! FIND WHAT STUTTERS: measures for a minute which Windows driver blocks the computer longest.
//!
//! Windows tells this only to an administrator. The app itself never becomes one: it starts a
//! second copy of itself with a flag (`helper`), for which Windows asks. The two share a folder
//! (`exchange`). Never while recording, and a take that starts ends the measurement.

#[cfg(windows)]
mod elevate;
mod exchange;
#[cfg(windows)]
mod helper;
#[cfg(windows)]
mod kernel_trace;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rr_diagnostics::{advice_for_driver, DriverReport, BLOCK_LIMIT_US};
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::State;

use crate::commands::{lock_engine, SharedEngine};
use crate::engine_bridge::DesktopEngine;
use exchange::{Exchange, Order};

const MEASURE_SECS: u32 = 60;
/// Longer than the helper's own limit (`helper::HARD_LIMIT`).
const PATIENCE: Duration = Duration::from_secs(20);
const LOOK_EVERY: Duration = Duration::from_millis(100);

static BUSY: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);

/// Started only to measure? Then this does it.
pub fn was_asked() -> bool {
    let mut args = std::env::args_os().skip(1);
    let asked = args.next().as_deref() == Some(exchange::FLAG.as_ref());
    #[cfg(windows)]
    if let Some(order) = asked.then(|| Order::read(args)).flatten() {
        helper::run(&order);
    }
    asked
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CulpritDto {
    driver: String,
    /// "Intel graphics"; empty if not known.
    whose: &'static str,
    longest_us: u64,
    over_limit: u64,
    advice: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverVerdictDto {
    secs: u32,
    /// The longest block of all, also when it is harmless.
    longest_us: u64,
    events_lost: u64,
    /// Drivers that block longer than a recording likes. Empty = all fine.
    culprits: Vec<CulpritDto>,
}

fn verdict(report: DriverReport) -> DriverVerdictDto {
    DriverVerdictDto {
        secs: report.secs,
        longest_us: report.drivers.first().map_or(0, |d| d.longest_us),
        events_lost: report.events_lost,
        culprits: report
            .drivers
            .into_iter()
            .filter(|d| d.longest_us >= BLOCK_LIMIT_US)
            .map(|d| {
                let (whose, advice) = advice_for_driver(&d.driver);
                CulpritDto {
                    driver: d.driver,
                    whose,
                    longest_us: d.longest_us,
                    over_limit: d.over_limit,
                    advice,
                }
            })
            .collect(),
    }
}

/// Why nothing may be measured now.
fn in_the_way(engine: &DesktopEngine) -> Option<&'static str> {
    if engine.is_recording() {
        Some("Not while recording")
    } else if engine.recorder.must_stay_open() {
        Some("The last take is still being written. Try again in a minute")
    } else if engine.always_record.config.enabled {
        Some("Switch ALWAYS-RECORD off first: this never runs while something is recorded")
    } else {
        None
    }
}

/// `started` is told when Windows has given permission and the measurement runs.
#[tauri::command]
pub async fn measure_drivers(
    window: tauri::WebviewWindow,
    engine: State<'_, SharedEngine>,
    started: Channel<u32>,
) -> Result<DriverVerdictDto, String> {
    if let Some(why) = in_the_way(&*lock_engine(&engine)?) {
        return Err(why.to_owned());
    }
    let _turn = Turn::take().ok_or("It is measuring already")?;
    let shared = Arc::clone(&engine.0);
    let owner = owner_of(&window);
    tauri::async_runtime::spawn_blocking(move || {
        measure(
            &shared,
            &std::env::temp_dir(),
            PATIENCE,
            |order| start_helper(order, owner),
            || {
                let _ = started.send(MEASURE_SECS);
            },
        )
    })
    .await
    .map_err(|e| format!("the measurement stopped: {e}"))?
    .map(verdict)
}

#[tauri::command]
pub fn stop_measuring_drivers() {
    STOP.store(true, Ordering::Relaxed);
}

/// One measurement at a time.
struct Turn;

impl Turn {
    fn take() -> Option<Self> {
        if BUSY.swap(true, Ordering::SeqCst) {
            return None;
        }
        STOP.store(false, Ordering::Relaxed);
        Some(Self)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::SeqCst);
    }
}

/// The helper as the app sees it. `None` = Windows does not say whether it still runs.
trait Helper {
    fn has_ended(&self) -> Option<bool>;
}

/// Runs the helper from start to end. The engine is only looked at, so a take never waits.
fn measure<H: Helper>(
    engine: &Mutex<DesktopEngine>,
    parent: &Path,
    patience: Duration,
    start: impl FnOnce(&Order) -> Result<H, String>,
    on_start: impl FnOnce(),
) -> Result<DriverReport, String> {
    let exchange = Exchange::create(parent)
        .map_err(|e| format!("the temporary folder is not writable: {e}"))?;
    let order = Order {
        app: std::process::id(),
        secs: MEASURE_SECS,
        folder: exchange.folder().to_owned(),
    };
    let over = AtomicBool::new(false);
    let cut_short = Mutex::new(None);
    let answer = std::thread::scope(|s| {
        // Also while Windows waits for an answer: a take may start by remote control.
        s.spawn(|| {
            let why = watch(engine, &over);
            if why.is_some() || STOP.load(Ordering::Relaxed) {
                exchange.ask_to_stop();
            }
            if let Ok(mut c) = cut_short.lock() {
                *c = why;
            }
        });
        let answer = start(&order).and_then(|helper| {
            on_start();
            wait_for(&helper, &exchange, patience)
        });
        over.store(true, Ordering::Relaxed);
        answer
    });
    exchange.remove();
    // Numbers from a measurement that was in the way of a take would only confuse.
    match cut_short.into_inner() {
        Ok(Some(why)) => Err(format!("Stopped. {why}")),
        _ => answer,
    }
}

/// Until it is over, the operator stops it, or something is recorded (then: what).
fn watch(engine: &Mutex<DesktopEngine>, over: &AtomicBool) -> Option<&'static str> {
    while !over.load(Ordering::Relaxed) && !STOP.load(Ordering::Relaxed) {
        let why = match engine.lock() {
            Ok(e) => in_the_way(&e),
            Err(_) => Some("The recorder has a problem"),
        };
        if why.is_some() {
            return why;
        }
        std::thread::sleep(LOOK_EVERY);
    }
    None
}

fn wait_for<H: Helper>(
    helper: &H,
    exchange: &Exchange,
    patience: Duration,
) -> Result<DriverReport, String> {
    let deadline = Instant::now() + Duration::from_secs(u64::from(MEASURE_SECS)) + patience;
    loop {
        let ended = helper.has_ended();
        // A file that is still being written does not read yet.
        if ended.unwrap_or(true) {
            match exchange.read() {
                Ok(answer) => return answer,
                Err(e) if ended == Some(true) => return Err(e),
                Err(_) => {}
            }
        }
        if Instant::now() >= deadline {
            exchange.ask_to_stop();
            return Err("The measurement did not end. Nothing was measured".to_owned());
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

#[cfg(windows)]
fn owner_of(window: &tauri::WebviewWindow) -> isize {
    window.hwnd().map_or(0, |h| h.0 as isize)
}
#[cfg(not(windows))]
fn owner_of(_: &tauri::WebviewWindow) -> isize {
    0
}

#[cfg(windows)]
use elevate::start_helper;

#[cfg(not(windows))]
struct NoHelper;
#[cfg(not(windows))]
impl Helper for NoHelper {
    fn has_ended(&self) -> Option<bool> {
        Some(true)
    }
}
#[cfg(not(windows))]
fn start_helper(_: &Order, _: isize) -> Result<NoHelper, String> {
    Err("Only Windows can be measured".to_owned())
}

#[cfg(test)]
#[path = "driver_watch_tests.rs"]
mod tests;
