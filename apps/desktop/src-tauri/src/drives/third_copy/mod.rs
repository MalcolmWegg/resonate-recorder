//! A third drive: a full copy of the recording folder, made after each take (Q23, Q34, Q36, Q37).
//! It may be slow or far away, a NAS for example. The recorder itself never waits for it.
//!
//! In the folder that was chosen, each recording folder gets one of its own with its name. What
//! is there is the same as on the main drive: takes, reports, checksum lists, take list, sides.
//! Nothing is ever deleted there, except the old file of a take that has another name now.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::cart::commands::{lock_engine, SharedEngine};
use crate::cart::engine_bridge::DesktopEngine;
use crate::drives::cards::Said;
use crate::system::stay_alive::keep_doing;

mod book;
#[cfg(test)]
mod third_copy_tests;
mod work;

pub const BANNER_THIRD: &str = "THIRD_DRIVE";
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// Where the copy goes. Kept in the settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Place {
    /// Empty = there is no third drive.
    pub dir: String,
    /// Also written into the folder. A network drive that is not connected often leaves an empty
    /// folder behind, on the computer's own drive.
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Order {
    /// Copy to this folder from now on.
    Use { dir: String },
    /// No third copy any more. What is there stays.
    Off,
    /// Look again after a fault, and compare everything that is there.
    Again,
    /// Finish the copy and let go of the drive, if it can be taken out.
    Eject,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThirdDto {
    /// `OFF`, `READY`, `BUSY`, `AWAY`, `FULL` or `FAULT`.
    pub state: &'static str,
    /// The folder that was chosen, and the one in it that is the copy.
    pub dir: String,
    pub at: String,
    pub free_gb: f64,
    pub total_gb: f64,
    pub on_it: usize,
    pub waiting: usize,
    /// What is being done at this moment.
    pub now: Option<String>,
    pub problems: Vec<String>,
    /// It is no help if the recording drive fails.
    pub same_drive: bool,
    /// The answer to the last order.
    pub said: Option<Said>,
}

#[derive(Debug, Default)]
pub struct Third {
    pub place: Place,
    pub order: Option<Order>,
    pub show: ThirdDto,
    /// Files of the main drive may be open.
    pub reads: bool,
}

pub fn watch(shared: &Arc<Mutex<DesktopEngine>>) {
    let mut worker = work::Worker::default();
    keep_doing("third-copy", Arc::clone(shared), move |shared| {
        std::thread::sleep(LOOK_EVERY);
        worker.round(shared);
        ControlFlow::Continue(())
    });
}

/// May the copy of `folders` go to `dir`? A copy inside of what is copied would never end.
fn may_use(dir: &Path, folders: &[PathBuf]) -> Result<(), String> {
    let full = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let to = full(dir);
    for f in folders.iter().map(|f| full(f)) {
        if to.starts_with(&f) || f.starts_with(&to) {
            return Err(format!(
                "the third drive must not be inside {}, or that one inside it. Choose another folder, best on another drive",
                f.display()
            ));
        }
    }
    Ok(())
}

impl DesktopEngine {
    pub(crate) fn order_third(&mut self, order: Order) -> Result<(), String> {
        if let Order::Use { dir } = &order {
            let dir = dir.trim();
            if dir.is_empty() || !Path::new(dir).is_absolute() {
                return Err("choose a folder for the third copy".into());
            }
            crate::takes::recorder_bridge::fits_windows(dir)?;
            // The drive is asked by the thread that copies. It may take long to answer.
        } else if self.copies.third.place.dir.is_empty() {
            return Err("there is no third drive".into());
        }
        self.copies.third.show.said = None;
        self.copies.third.order = Some(order);
        Ok(())
    }
}

#[tauri::command]
pub fn get_third(engine: State<'_, SharedEngine>) -> Result<ThirdDto, String> {
    Ok(lock_engine(&engine)?.copies.third.show.clone())
}

/// The answer comes with [`get_third`].
#[tauri::command]
pub fn order_third(engine: State<'_, SharedEngine>, order: Order) -> Result<(), String> {
    lock_engine(&engine)?.order_third(order)
}
