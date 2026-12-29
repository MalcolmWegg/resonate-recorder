//! TAKE CHECK: listens to a take for clips, dropouts, rumble, hum and reversed polarity
//! (`rr_playback::TakeCheck`). It reads the file on the recording drive and knows nothing of the
//! recorder. By itself after each take, or a few seconds behind one that still rolls.

use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rr_bwf::{BwfError, BwfMetadata, BwfReader};
use rr_core::CLIP_THRESHOLD_DBFS;
use rr_playback::{Found, TakeCheck, Trouble};
use rr_timecode::{FrameRate, Timecode};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::cart::commands::{lock_engine, SharedEngine};
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::TakeDto;
use crate::drives::drive_space::BANNER_DRIVE_SLOW;
use crate::system::stay_alive::{keep_doing, lock};

/// Of each sort. All are counted.
const SHOWN: usize = 100;
const BLOCK: usize = 16_384;
const LOOK_EVERY: Duration = Duration::from_millis(700);
/// Between two blocks while a take rolls: the drive and the processor are the recorder's.
const REST_WHILE_ROLLING: Duration = Duration::from_millis(20);
const REPORTS_KEPT: usize = 200;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum When {
    /// Only when asked.
    Off,
    #[default]
    After,
    Rolling,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundDto {
    pub track: usize,
    pub name: String,
    /// `CLIP`, `DROPOUT`, `LOST`, `RUMBLE`, `HUM` or `REVERSED`.
    pub kind: &'static str,
    /// The level, the mains frequency or the other track.
    pub detail: String,
    pub sec: f64,
    pub length_secs: f64,
    /// Empty when the file has no timecode.
    pub tc: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportDto {
    /// Empty while the take rolls.
    pub take_id: String,
    pub done: bool,
    /// Why it could not be read to its end.
    pub failed: Option<String>,
    pub read_secs: f64,
    pub found: Vec<FoundDto>,
    /// How many more there were.
    pub more: usize,
    pub loudest: String,
}

#[derive(Debug, Default)]
pub struct Listening {
    pub when: When,
    /// Finished ones, the oldest first.
    pub reports: Vec<ReportDto>,
    /// The one that is being read, or that rolls.
    pub now: Option<ReportDto>,
    pub asked: Option<String>,
}

/// Not held at 0 dBFS as on the meters: 32-bit float keeps what is above it.
fn dbfs(linear: f32) -> f32 {
    // To a tenth, and never "-0.0".
    (200.0 * linear.max(1e-5).log10()).round() / 10.0 + 0.0
}

/// Timecode of the first frame, in samples, and its rate.
fn clock(meta: &BwfMetadata) -> Option<(u64, FrameRate)> {
    let (b, x) = meta.bext.as_ref().zip(meta.ixml.as_ref())?;
    let drop = x.speed.timecode_flag.as_deref() == Some("DF");
    let rate = FrameRate::parse(&x.speed.timecode_rate, drop).ok()?;
    Some((b.time_reference, rate))
}

struct Reader {
    path: PathBuf,
    check: TakeCheck,
    names: Vec<String>,
    /// Tracks without a microphone on them.
    skip: Vec<usize>,
    rate: u32,
    clock: Option<(u64, FrameRate)>,
}

impl Reader {
    /// `None` = there is nothing in the file yet.
    fn open(path: &Path, no_mic: &BTreeSet<String>) -> Result<Option<Self>, BwfError> {
        let meta = BwfReader::open_unfinished(path)?.metadata().clone();
        let (rate, channels) = (meta.format.sample_rate, usize::from(meta.format.channels));
        if rate == 0 || channels == 0 {
            return Ok(None);
        }
        let ixml = meta.ixml.as_ref();
        let name = |i: usize| {
            let at = |t: &&rr_bwf::TrackInfo| usize::from(t.interleave_index) == i + 1;
            let found = ixml.and_then(|x| x.tracks.iter().find(at));
            found.map_or_else(|| format!("CH {}", i + 1), |t| t.name.clone())
        };
        let names: Vec<String> = (0..channels).map(name).collect();
        let limit = 10f32.powf(CLIP_THRESHOLD_DBFS / 20.0);
        Ok(Some(Self {
            path: path.to_path_buf(),
            check: TakeCheck::new(channels, rate, limit, SHOWN),
            skip: (0..channels)
                .filter(|i| no_mic.contains(&names[*i]))
                .collect(),
            names,
            rate,
            clock: clock(&meta),
        }))
    }

    /// Everything the file has by now. Its header tells how much that is. False = stopped.
    fn catch_up(&mut self, go_on: &mut dyn FnMut() -> bool) -> Result<bool, BwfError> {
        let mut file = BwfReader::open_unfinished(&self.path)?;
        // The recorder writes the start of a take a moment after it has made the file.
        self.clock = clock(file.metadata());
        file.seek_frame(self.check.frames())?;
        let channels = self.names.len();
        let mut block = Vec::new();
        loop {
            if !go_on() {
                return Ok(false);
            }
            block.clear();
            if file.read_frames_f32(BLOCK, &mut block)? == 0 {
                return Ok(true);
            }
            for skip in &self.skip {
                block
                    .iter_mut()
                    .skip(*skip)
                    .step_by(channels)
                    .for_each(|s| *s = 0.0);
            }
            self.check.push(&block);
        }
    }

    fn secs(&self, frames: u64) -> f64 {
        frames as f64 / f64::from(self.rate)
    }

    fn dto(&self, f: &Found) -> FoundDto {
        let (kind, detail) = match f.what {
            Trouble::Clip(peak) => ("CLIP", format!("{:+.1} dBFS", dbfs(peak))),
            Trouble::Dropout => {
                let ms = self.secs(f.end - f.start) * 1000.0;
                ("DROPOUT", format!("{ms:.0} ms"))
            }
            Trouble::Lost => ("LOST", "silent from here on".into()),
            Trouble::Rumble(db) => ("RUMBLE", format!("{db:.0} dBFS")),
            Trouble::Hum(hz, db) => ("HUM", format!("{hz:.0} Hz mains, {db:.0} dBFS")),
            Trouble::Reversed(other) => ("REVERSED", format!("against {}", self.names[other])),
        };
        let tc = self.clock.and_then(|(from, rate)| {
            let at = Timecode::from_time_reference(from + f.start, rate, self.rate).ok()?;
            Some(at.format(rate))
        });
        FoundDto {
            track: f.track,
            name: self.names[f.track].clone(),
            kind,
            detail,
            sec: self.secs(f.start),
            length_secs: self.secs(f.end.saturating_sub(f.start)),
            tc: tc.unwrap_or_default(),
        }
    }

    fn report(&self, take_id: &str) -> ReportDto {
        let (found, more) = self.check.found();
        let peaks = self.check.peaks().iter().enumerate();
        let loudest = peaks
            .filter(|(i, _)| !self.skip.contains(i))
            .max_by(|a, b| a.1.total_cmp(b.1));
        ReportDto {
            take_id: take_id.to_owned(),
            done: false,
            failed: None,
            read_secs: self.secs(self.check.frames()),
            found: found.iter().map(|f| self.dto(f)).collect(),
            more,
            loudest: loudest.map_or_else(String::new, |(i, p)| {
                format!("{} {:+.1} dBFS", self.names[i], dbfs(*p))
            }),
        }
    }
}

type Shared = Arc<Mutex<DesktopEngine>>;

#[derive(Default)]
struct Worker {
    reader: Option<Reader>,
    /// Takes that were there before, or have had their turn.
    seen: Option<BTreeSet<String>>,
}

/// What one round works with.
struct Work {
    path: PathBuf,
    /// `None`: it rolls.
    take: Option<TakeDto>,
    no_mic: BTreeSet<String>,
}

impl DesktopEngine {
    fn rolling_file(&self) -> Option<PathBuf> {
        let main_is_open = self.recorder.main_is_open();
        let (main, backup, ..) = self.recorder.active_files()?;
        if main_is_open { Some(main) } else { backup }.map(PathBuf::from)
    }
}

impl Worker {
    fn next(&mut self, g: &mut DesktopEngine) -> Option<Work> {
        let tracks = g.state.tracks.iter();
        let no_mic = tracks
            .filter(|t| t.ltc_channel || t.slate)
            .map(|t| t.name.clone())
            .collect();
        let ids = || g.state.takes.iter().map(|t| t.id.clone());
        let seen = self.seen.get_or_insert_with(|| ids().collect());
        if g.is_recording() {
            let path = g
                .rolling_file()
                .filter(|_| g.listening.when == When::Rolling)?;
            return Some(Work {
                path,
                take: None,
                no_mic,
            });
        }
        let on_disk = |t: &TakeDto| {
            t.file_path
                .as_deref()
                .is_some_and(|p| Path::new(p).is_file())
        };
        let ready = |t: &TakeDto| !t.edit_owed && t.moving.is_none() && on_disk(t);
        let find = |id: &String| g.state.takes.iter().find(|t| t.id == *id);
        let asked = g.listening.asked.clone();
        if let Some(id) = &asked {
            let Some(t) = find(id).filter(|t| ready(t)).cloned() else {
                g.listening.asked = None;
                g.listening.keep(ReportDto {
                    take_id: id.clone(),
                    failed: Some("ITS FILE IS NOT THERE, OR IT IS BEING CHANGED".into()),
                    ..Default::default()
                });
                return None;
            };
            let path = t.file_path.clone().unwrap_or_default().into();
            return Some(Work {
                path,
                take: Some(t),
                no_mic,
            });
        }
        if g.listening.when == When::Off {
            seen.extend(ids());
            return None;
        }
        // The newest first: that is the one somebody waits for.
        let new = |t: &&TakeDto| !seen.contains(&t.id) && ready(t);
        let t = g.state.takes.iter().find(new).cloned()?;
        let path = t.file_path.clone().unwrap_or_default().into();
        Some(Work {
            path,
            take: Some(t),
            no_mic,
        })
    }

    fn round(&mut self, shared: &Shared) {
        let work = self.next(&mut lock(shared));
        let Some(work) = work else {
            // What was read of a take that rolls is needed until its place in the list is known.
            if !lock(shared).is_recording() {
                self.reader = None;
                lock(shared).listening.now = None;
            }
            return;
        };
        let id = work.take.as_ref().map(|t| t.id.clone()).unwrap_or_default();
        let done = self.read(shared, &work, &id);
        let mut g = lock(shared);
        let report = match done {
            // A take began, or it goes on: later.
            Ok(None) => return,
            Ok(Some(r)) => ReportDto { done: true, ..r },
            Err(_) if work.take.is_none() => {
                // The recording drive says itself what is wrong with it.
                self.reader = None;
                return;
            }
            Err(e) => ReportDto {
                take_id: id.clone(),
                failed: Some(format!("THE TAKE CANNOT BE READ ({e})")),
                ..Default::default()
            },
        };
        self.reader = None;
        if let Some(seen) = &mut self.seen {
            seen.insert(id.clone());
        }
        if g.listening.asked.as_ref() == Some(&id) {
            g.listening.asked = None;
        }
        g.listening.now = None;
        g.listening.keep(report);
    }

    /// `None` = not to its end.
    fn read(
        &mut self,
        shared: &Shared,
        work: &Work,
        id: &str,
    ) -> Result<Option<ReportDto>, BwfError> {
        // The take that rolled a moment ago may have got another name since.
        let ours = |r: &Reader| r.path == work.path || (work.take.is_some() && !r.path.is_file());
        let mut reader = match self.reader.take().filter(ours) {
            Some(r) => r,
            None => match Reader::open(&work.path, &work.no_mic)? {
                Some(r) => r,
                None => return Ok(None),
            },
        };
        reader.path.clone_from(&work.path);
        let rolls = work.take.is_none();
        let mut blocks = 0u32;
        let mut go_on = || {
            blocks += 1;
            let recording = {
                let g = lock(shared);
                let slow = g.state.banners.iter().any(|b| b.code == BANNER_DRIVE_SLOW);
                if g.is_recording() != rolls || (rolls && slow) {
                    return false;
                }
                rolls
            };
            if recording && blocks > 1 {
                std::thread::sleep(REST_WHILE_ROLLING);
            }
            true
        };
        let mut all = reader.catch_up(&mut go_on)?;
        if all && !rolls {
            reader.check.end();
        }
        let mut report = reader.report(id);
        if let Some(take) = work
            .take
            .as_ref()
            .filter(|t| all && report.read_secs + 1.0 < t.duration_secs)
        {
            report.failed = Some(format!(
                "ONLY THE FIRST {:.0} OF {:.0} SECONDS COULD BE READ",
                report.read_secs, take.duration_secs
            ));
        }
        all &= !rolls;
        lock(shared).listening.now = Some(report.clone());
        self.reader = Some(reader);
        Ok(all.then_some(report))
    }
}

impl Listening {
    fn keep(&mut self, report: ReportDto) {
        self.reports.retain(|r| r.take_id != report.take_id);
        self.reports.push(report);
        let old = self.reports.len().saturating_sub(REPORTS_KEPT);
        self.reports.drain(..old);
    }
}

pub fn watch(shared: &Shared) {
    let mut worker = Worker::default();
    keep_doing("take-check", Arc::clone(shared), move |shared| {
        std::thread::sleep(LOOK_EVERY);
        worker.round(shared);
        ControlFlow::Continue(())
    });
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningDto {
    pub when: When,
    pub now: Option<ReportDto>,
    /// Of the take that was asked about.
    pub report: Option<ReportDto>,
    /// Of the newest take that has one.
    pub latest: Option<ReportDto>,
    pub waiting: bool,
}

#[tauri::command]
pub fn get_take_check(
    engine: State<'_, SharedEngine>,
    take_id: Option<String>,
) -> Result<ListeningDto, String> {
    let g = lock_engine(&engine)?;
    let l = &g.listening;
    let of = |id: &String| l.reports.iter().find(|r| r.take_id == *id).cloned();
    Ok(ListeningDto {
        when: l.when,
        now: l.now.clone(),
        report: take_id.as_ref().and_then(of),
        latest: g.state.takes.first().and_then(|t| of(&t.id)),
        waiting: take_id.is_some() && l.asked == take_id,
    })
}

#[tauri::command]
pub fn check_take(engine: State<'_, SharedEngine>, take_id: String) -> Result<(), String> {
    let mut g = lock_engine(&engine)?;
    if g.is_recording() {
        return Err("Stop the take first".into());
    }
    g.listening.reports.retain(|r| r.take_id != take_id);
    g.listening.asked = Some(take_id);
    Ok(())
}

#[tauri::command]
pub fn set_take_check(engine: State<'_, SharedEngine>, when: When) -> Result<(), String> {
    lock_engine(&engine)?.listening.when = when;
    crate::system::app_settings::update(|s| s.take_check = when)
}

#[cfg(test)]
#[path = "take_listen_tests.rs"]
mod tests;
