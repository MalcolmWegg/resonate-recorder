//! The one-minute test: as much sound as a real take has, on the real recording drives, by the
//! same writers. At the end it says "ready", or what would not have held.
//!
//! Its files lie in a folder of their own and go away again. REC ends it at once.

mod judge;
mod work;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rr_diagnostics::PreflightReport;
use serde::Serialize;
use tauri::State;

use crate::audio::audio_io::{open_slot, CaptureHealth};
use crate::cart::commands::{lock_engine, SharedEngine};
use crate::cart::engine_bridge::DesktopEngine;
use crate::system::{fast_thread, hold_memory};
use crate::takes::recorder_bridge::{build_start_params, RecordStartParams};

const LENGTH: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestDto {
    pub running: bool,
    pub secs: u32,
    pub of_secs: u32,
    /// Why there is no result.
    pub ended: Option<String>,
    pub report: Option<PreflightReport>,
}

/// The test of one engine. Cheap to copy.
#[derive(Clone, Default)]
pub struct TestMinute {
    stop: Arc<AtomicBool>,
    shown: Arc<Mutex<TestDto>>,
}

/// What a test needs to know before it starts.
struct Plan {
    params: RecordStartParams,
    folders: Vec<PathBuf>,
    /// The input that is open.
    input: Option<Arc<CaptureHealth>>,
    length: Duration,
}

impl TestMinute {
    pub fn shown(&self) -> TestDto {
        open_slot(&self.shown).clone()
    }

    /// Does not wait: REC has no time for that.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    fn start(&mut self, plan: Plan) -> Result<(), String> {
        if self.shown().running {
            return Err("The one-minute test is already running".into());
        }
        // A new one, so that an old test that still tidies up stays stopped.
        self.stop = Arc::default();
        *open_slot(&self.shown) = TestDto {
            running: true,
            of_secs: plan.length.as_secs() as u32,
            ..TestDto::default()
        };
        let me = self.clone();
        let done = fast_thread::spawn("rr-test-minute", move || {
            let _over = Over(me.clone());
            fast_thread::for_disk();
            let end = work::run(&plan, &me.stop, |secs| open_slot(&me.shown).secs = secs);
            let mut shown = open_slot(&me.shown);
            match end {
                Ok(seen) => shown.report = Some(judge::judge(&seen, hold_memory::held())),
                Err(why) => shown.ended = Some(why),
            }
        });
        if let Err(e) = done {
            *open_slot(&self.shown) = TestDto::default();
            return Err(e);
        }
        Ok(())
    }
}

/// However the test ends, another one may start.
struct Over(TestMinute);

impl Drop for Over {
    fn drop(&mut self) {
        let mut shown = open_slot(&self.0.shown);
        shown.running = false;
        if std::thread::panicking() {
            shown.ended = Some("the test itself stopped unexpectedly".into());
        }
    }
}

impl DesktopEngine {
    fn start_test_minute(&mut self) -> Result<TestDto, String> {
        if self.is_recording() {
            return Err("A take is rolling. Test before or after it".into());
        }
        if self.installing_update {
            return Err("An update is being installed".into());
        }
        let live = self.audio.live_active;
        let format = (self.audio.active_channels, self.audio.active_sample_rate);
        let format = live.then_some(format);
        let params = build_start_params(&self.state, format, self.utc_offset_secs());
        if params.armed_tracks.is_empty() {
            return Err("No tracks armed. Arm the tracks of the next take first".into());
        }
        self.test_minute.start(Plan {
            params,
            folders: self.recorder.folders(),
            input: live.then(|| Arc::clone(&self.audio.health)),
            length: LENGTH,
        })?;
        Ok(self.test_minute.shown())
    }
}

#[tauri::command]
pub fn start_test_minute(engine: State<'_, SharedEngine>) -> Result<TestDto, String> {
    lock_engine(&engine)?.start_test_minute()
}

#[tauri::command]
pub fn get_test_minute(engine: State<'_, SharedEngine>) -> Result<TestDto, String> {
    Ok(lock_engine(&engine)?.test_minute.shown())
}

#[tauri::command]
pub fn stop_test_minute(engine: State<'_, SharedEngine>) -> Result<TestDto, String> {
    let guard = lock_engine(&engine)?;
    guard.test_minute.stop();
    Ok(guard.test_minute.shown())
}

#[cfg(test)]
#[path = "minute_tests.rs"]
mod tests;
