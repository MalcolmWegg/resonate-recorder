//! The tape's own thread: from the queue into files of five minutes.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rr_bwf::{BwfWriter, TrackInfo};
use rr_storage::query_disk_space;

use super::segments::{open_next_segment, prune_oldest_segments};
use super::tape::{Recovery, TapeQueue};
use super::{say, SEGMENT_SECS};
use crate::audio::audio_io::ArChunk;
use crate::takes::drive_writer::ChannelMap;

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

/// Which moment of the day a frame of the sound card is.
pub(super) struct Anchor {
    pub(super) abs: u64,
    pub(super) time_reference: u64,
    /// Samples from midnight to midnight.
    pub(super) day: u64,
}

impl Anchor {
    fn time_of(&self, abs: u64) -> u64 {
        (i128::from(self.time_reference) + i128::from(abs) - i128::from(self.abs))
            .rem_euclid(i128::from(self.day)) as u64
    }
}

/// What the tape is written with, and where it tells how it is doing.
pub(super) struct TapeJob {
    pub(super) dir: PathBuf,
    /// One per channel of the files.
    pub(super) names: Vec<TrackInfo>,
    pub(super) map: ChannelMap,
    pub(super) fps: String,
    pub(super) sample_rate: u32,
    pub(super) max_bytes: u64,
    pub(super) min_free_gb: f64,
    /// Every file gets its time from here, so sound that was lost never shifts the timecode.
    pub(super) anchor: Anchor,
    pub(super) queue: Arc<TapeQueue>,
    pub(super) paused: Arc<Mutex<bool>>,
    pub(super) message: Arc<Mutex<String>>,
    /// The message while all is well.
    pub(super) armed: String,
    pub(super) fault: Arc<Mutex<Option<String>>>,
}

pub(super) struct TapeWriter {
    job: TapeJob,
    file: Option<BwfWriter>,
    frames_in_file: u64,
    /// The frame that follows on from what is in the file.
    next_abs: Option<u64>,
    mapped: Vec<f32>,
    failing: bool,
    recovery: Recovery,
}

impl TapeWriter {
    /// `second` = samples that come in in one second.
    pub(super) fn new(job: TapeJob, second: u64) -> Self {
        Self {
            job,
            file: None,
            frames_in_file: 0,
            next_abs: None,
            mapped: Vec::with_capacity(4096),
            failing: false,
            recovery: Recovery {
                kept_up: second,
                lost: 0,
                good: 0,
            },
        }
    }

    /// Until `stop` says so, or its other end is gone from the sound side.
    pub(super) fn run(mut self, sound: &Receiver<ArChunk>, stop: &Receiver<()>) {
        if let Err(e) = fs::create_dir_all(&self.job.dir) {
            self.fault(format!("create _AlwaysRecord dir: {e}"));
        }
        // Report the real state immediately instead of "ARMED" until the first block arrives.
        self.is_low_on_space();
        let mut stopping = false;
        loop {
            // Whatever is still queued belongs to this segment: write it before letting go.
            stopping = stopping || stop.try_recv().is_ok();
            let next = if stopping {
                sound.try_recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                sound.recv_timeout(Duration::from_millis(200))
            };
            match next {
                Ok(chunk) => self.take(&chunk),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        self.close();
    }

    fn take(&mut self, chunk: &ArChunk) {
        #[cfg(test)]
        assert!(chunk.samples[..] != [f32::MAX], "tape: fault on purpose");
        let n = chunk.samples.len() as u64;
        self.job.queue.waiting.fetch_sub(n, Ordering::AcqRel);
        // After a hole (lost sound, or a pause for want of space) a new file begins, with its
        // own time.
        if self.next_abs.take().is_some_and(|e| e != chunk.abs_frame) {
            self.close();
        }
        if self.file.is_none() {
            if self.is_low_on_space() {
                return;
            }
            self.goes_on();
            self.open(chunk.abs_frame);
        }
        self.write(chunk);
    }

    fn open(&mut self, abs: u64) {
        let j = &self.job;
        let _ = prune_oldest_segments(&j.dir, j.max_bytes);
        let time = j.anchor.time_of(abs);
        self.frames_in_file = 0;
        match open_next_segment(&j.dir, &j.names, j.sample_rate, &j.fps, time) {
            Ok(file) => self.file = Some(file),
            Err(e) => self.fault(e),
        }
    }

    fn write(&mut self, chunk: &ArChunk) {
        let Some(file) = self.file.as_mut() else {
            return;
        };
        let mapped = self.job.map.map(&chunk.samples, &mut self.mapped);
        let frames = (mapped.len() / self.job.names.len().max(1)) as u64;
        if let Err(e) = file.write_interleaved_f32(mapped) {
            self.fault(format!("write to {}: {e}", self.job.dir.display()));
            return self.close();
        }
        self.frames_in_file += frames;
        self.next_abs = Some(chunk.abs_frame + frames);
        let rate = self.job.sample_rate;
        self.recovery.wrote(frames, rate, &self.job.queue);
        if std::mem::take(&mut self.failing) {
            say(&self.job.fault, None);
        }
        if self.frames_in_file >= SEGMENT_SECS * u64::from(rate) {
            self.close();
            let _ = prune_oldest_segments(&self.job.dir, self.job.max_bytes);
        }
    }

    fn close(&mut self) {
        if let Some(done) = self.file.take() {
            let _ = done.finalize();
        }
    }

    fn fault(&mut self, what: String) {
        say(&self.job.fault, Some(what));
        self.failing = true;
    }

    /// The tape leaves the last of the drive to the takes.
    fn is_low_on_space(&self) -> bool {
        let j = &self.job;
        let Ok((free, _)) = query_disk_space(&j.dir) else {
            return false;
        };
        let (free_gb, floor) = (free as f64 / GB, j.min_free_gb);
        let low = free_gb < floor;
        if low {
            if let Ok(mut p) = j.paused.lock() {
                *p = true;
            }
            if let Ok(mut m) = j.message.lock() {
                *m = format!("PAUSED — Drive free space {free_gb:.1} GB < {floor:.0} GB safety floor (protects the take drive)");
            }
        }
        low
    }

    /// If it was paused, it is not any more.
    fn goes_on(&self) {
        let j = &self.job;
        let was = j.paused.lock().is_ok_and(|mut p| std::mem::take(&mut *p));
        if let Some(mut m) = was.then(|| j.message.lock().ok()).flatten() {
            m.clone_from(&j.armed);
        }
    }
}

/// Start the thread. Whoever drops the sender of `stop` or uses it ends it.
pub(super) fn start(
    job: TapeJob,
    second: u64,
    sound: Receiver<ArChunk>,
) -> Result<mpsc::Sender<()>, String> {
    let (stop_tx, stop) = mpsc::channel();
    crate::system::fast_thread::spawn("rr-tape", move || {
        crate::system::fast_thread::for_disk();
        let _told = super::ToldIfItDies(Arc::clone(&job.fault));
        TapeWriter::new(job, second).run(&sound, &stop);
    })?;
    Ok(stop_tx)
}
