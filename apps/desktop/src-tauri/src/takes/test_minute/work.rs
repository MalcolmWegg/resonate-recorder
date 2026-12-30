//! Writes the sound of the test and watches what happens meanwhile.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::Plan;
use crate::audio::audio_io::CaptureHealth;
use crate::drives::drive_space::room_on;
use crate::system::hold_memory;
use crate::takes::drive_writer::{DriveWriter, NotOpened, OpeningDrive, TakeFeed};
use crate::takes::recorder_bridge::{bytes_per_sec, files_like};
use crate::timecode::tc_clock::{parse_frame_rate, tc_day_samples};

/// Copies leave out what begins like this (`third_copy::book::files_in`).
pub(super) const FOLDER: &str = ".resonate-test";
const NAME: &str = "ONE_MINUTE_TEST";
/// The recorder's sound comes in pieces like this.
const STEP: Duration = Duration::from_millis(10);
/// A pause longer than this is worth mentioning.
pub(super) const PAUSE: Duration = Duration::from_millis(100);
/// How long a drive may take to open and to close the file.
const PATIENCE: Duration = Duration::from_secs(15);
/// Room a drive needs beyond the test itself.
const SPARE_BYTES: u64 = 1 << 30;

#[derive(Debug, Clone, Default)]
pub(super) struct DriveSeen {
    pub folder: PathBuf,
    pub error: Option<String>,
    /// The most sound that waited for this drive.
    pub waited_secs: f64,
    /// How long it took to write the rest and close the file.
    pub close_secs: f64,
    pub written_mb: u64,
}

#[derive(Debug, Clone, Default)]
pub(super) struct InputSeen {
    pub lost_ms: u64,
    pub restarts: u64,
    pub secs: f64,
    pub trouble: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Seen {
    pub secs: f64,
    pub tracks: usize,
    pub longest_pause: Duration,
    pub pauses: u32,
    pub drives: Vec<DriveSeen>,
    pub input: Option<InputSeen>,
    pub least_free_mb: Option<u64>,
}

/// One drive during the test.
struct Lane {
    seen: DriveSeen,
    drive: Option<DriveWriter>,
}

fn tidy(folder: &Path) {
    let dir = folder.join(FOLDER);
    let Ok(files) = std::fs::read_dir(&dir) else {
        return;
    };
    for f in files.flatten() {
        if f.file_name().to_string_lossy().starts_with(NAME) {
            let _ = std::fs::remove_file(f.path());
        }
    }
    // Stays if there is anything else in it.
    let _ = std::fs::remove_dir(dir);
}

fn open(plan: &Plan, folder: &Path) -> Result<DriveWriter, String> {
    let rate = plan.params.sample_rate.max(8_000);
    let tracks = plan.params.armed_tracks.len();
    let need = bytes_per_sec(rate, plan.params.bit_depth, tracks) * plan.length.as_secs();
    if room_on(folder).is_some_and(|free| free < need + SPARE_BYTES) {
        return Err("there is not enough room for the test".into());
    }
    tidy(folder);
    let (config, map) = files_like(&plan.params, rate)?;
    let day = tc_day_samples(parse_frame_rate(&plan.params.fps), rate);
    let until = Instant::now() + PATIENCE;
    let drive = OpeningDrive::begin(folder.join(FOLDER), config, map, day)?;
    let _: HashSet<String> = drive.names(until)?;
    let name = format!("{NAME}.WAV");
    drive.open(&name);
    match drive.opened(until) {
        Ok(()) => Ok(drive.keep(&name)),
        Err(NotOpened::NameTaken(e) | NotOpened::Failed(e)) => Err(e),
    }
}

/// Quiet noise, different in every channel, so that no drive can make it smaller.
fn sound(channels: usize, rate: u32) -> Vec<Arc<Vec<f32>>> {
    let mut x = 0x9E37_79B9_u32;
    let piece = rate as usize / 100 * channels;
    let mut noise = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (f64::from(x) / f64::from(u32::MAX) - 0.5) as f32 * 0.01
    };
    let mut pieces = Vec::new();
    pieces.resize_with(16, || Arc::new((0..piece).map(|_| noise()).collect()));
    pieces
}

/// What the input had counted when the test began.
struct InputBefore<'a>(&'a CaptureHealth, u64, u64, u64);

impl<'a> InputBefore<'a> {
    fn now(h: &'a CaptureHealth) -> Self {
        let lost = h.dropped_samples.load(Ordering::Relaxed);
        let frames = h.frames_captured.load(Ordering::Relaxed);
        Self(h, lost, frames, h.restarts().count)
    }

    fn since(&self, (channels, rate): (usize, u32)) -> InputSeen {
        let Self(_, lost, frames, restarts) = Self::now(self.0);
        let per_ms = channels.max(1) as u64 * u64::from(rate) / 1_000;
        InputSeen {
            lost_ms: lost.saturating_sub(self.1).div_ceil(per_ms.max(1)),
            restarts: restarts.saturating_sub(self.3),
            secs: frames.saturating_sub(self.2) as f64 / f64::from(rate.max(1)),
            trouble: self.0.trouble(),
        }
    }
}

/// The error says why there is no result.
pub(super) fn run(plan: &Plan, stop: &AtomicBool, mut at: impl FnMut(u32)) -> Result<Seen, String> {
    let rate = plan.params.sample_rate.max(8_000);
    let channels = plan.params.input_channels.max(1);
    let mut lanes: Vec<Lane> = plan
        .folders
        .iter()
        .map(|folder| {
            let drive = open(plan, folder);
            let seen = DriveSeen {
                folder: folder.clone(),
                error: drive.as_ref().err().cloned(),
                ..DriveSeen::default()
            };
            Lane {
                seen,
                drive: drive.ok(),
            }
        })
        .collect();
    if lanes.iter().all(|l| l.drive.is_none()) {
        let why = lanes.iter().map(|l| {
            let e = l.seen.error.as_deref().unwrap_or_default();
            format!("{}: {e}", l.seen.folder.display())
        });
        return Err(why.collect::<Vec<_>>().join("; "));
    }
    let mut feed = TakeFeed::new(lanes.iter().filter_map(|l| l.drive.as_ref()), rate);
    let pieces = sound(channels, rate);
    let before = plan.input.as_deref().map(InputBefore::now);
    let mut seen = Seen {
        tracks: plan.params.armed_tracks.len(),
        ..Seen::default()
    };

    let begin = Instant::now();
    let (mut last, mut pushed, mut told) = (begin, 0_u32, 0);
    let stopped = loop {
        std::thread::sleep(STEP);
        let now = Instant::now();
        let pause = now - last;
        last = now;
        seen.longest_pause = seen.longest_pause.max(pause);
        seen.pauses += u32::from(pause > PAUSE);
        let gone = now - begin;
        while pushed < (gone.as_millis() / STEP.as_millis()) as u32 {
            feed.push(Arc::clone(&pieces[pushed as usize % pieces.len()]));
            pushed += 1;
        }
        for l in &mut lanes {
            if let Some(d) = &l.drive {
                let waits = d.status.waiting() as f64 / f64::from(rate);
                l.seen.waited_secs = l.seen.waited_secs.max(waits);
            }
        }
        if stop.load(Ordering::Acquire) {
            break true;
        }
        if gone.as_secs() as u32 != told {
            told = gone.as_secs() as u32;
            at(told);
            let free = hold_memory::free_mb();
            seen.least_free_mb = seen.least_free_mb.into_iter().chain(free).min();
        }
        if gone >= plan.length {
            break false;
        }
    };
    seen.secs = begin.elapsed().as_secs_f64();
    seen.input = before.map(|b| b.since((channels, rate)));
    drop(feed);

    let frames = u64::from(pushed) * u64::from(rate / 100);
    let end = Instant::now();
    lanes
        .iter()
        .filter_map(|l| l.drive.as_ref())
        .for_each(DriveWriter::end);
    for l in &mut lanes {
        if let Some(d) = l.drive.take() {
            let closed = d.status.wait_closed(PATIENCE.saturating_sub(end.elapsed()));
            l.seen.close_secs = end.elapsed().as_secs_f64();
            l.seen.error = d.status.error().or_else(|| {
                let trouble = d.status.trouble().map(|t| t.why);
                let late = || Some("it did not finish the file in time".to_owned());
                trouble.or_else(|| if closed { None } else { late() })
            });
            let written = d.status.written();
            if l.seen.error.is_none() && written != frames {
                l.seen.error = Some(format!("{written} of {frames} frames arrived"));
            }
            let size = d.path.metadata().map_or(0, |m| m.len());
            l.seen.written_mb = size / 1_000_000;
        }
        // A drive that hangs would hold up this thread, and nobody else.
        if l.seen.error.as_deref() != Some("the drive does not answer") {
            tidy(&l.seen.folder);
        }
    }
    if stopped {
        return Err("The test was stopped".into());
    }
    seen.drives = lanes.into_iter().map(|l| l.seen).collect();
    Ok(seen)
}
