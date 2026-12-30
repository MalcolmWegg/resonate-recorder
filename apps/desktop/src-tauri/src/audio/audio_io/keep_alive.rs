//! Opens the capture stream and keeps it running: when a sound card stops delivering audio,
//! the input is opened again on its own, also in the middle of a take. Outputs use the same
//! [`StallWatch`].

use super::capture::*;
use super::comeback::Comeback;
use super::devices::{Kind, OpenDevice};
use super::pro_audio::ProAudio;
use super::*;
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::thread::JoinHandle;

/// Sound the system keeps for us while the computer stalls. By default that is 20 ms (WASAPI)
/// or 100 ms (ALSA), and what comes later is lost. A larger buffer costs nothing: packets still
/// arrive every 10 or 25 ms.
pub const STALL: Duration = Duration::from_secs(1);
pub(crate) const WATCH_EVERY: Duration = Duration::from_millis(100);
/// Looks in a row without any audio before a stream counts as stopped.
const QUIET_LOOKS: u32 = 8;
/// The same when the sound system has reported an error as well.
const FAILED_LOOKS: u32 = 2;
/// Looks with sound after an error until it counts as a hiccup.
const GOOD_LOOKS: u32 = 3;
/// Looks between further attempts.
const RETRY_LOOKS: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    /// Never started, or quiet for a moment only.
    Waiting,
    Running,
    /// It has stopped: open it again.
    Stopped,
    /// Opening it again did not help so far.
    StillStopped,
}

/// Notices that a running stream has stopped. Counting looks, not time, means a frozen
/// computer is not mistaken for a stopped stream.
#[derive(Default)]
pub(crate) struct StallWatch {
    seen: u64,
    quiet: u32,
    retrying: bool,
}

impl StallWatch {
    /// Look at the frames handled so far, every [`WATCH_EVERY`]. `failed`: an error came in.
    pub(crate) fn look(&mut self, frames: u64, failed: bool) -> Look {
        if frames != self.seen {
            (self.seen, self.quiet, self.retrying) = (frames, 0, false);
            return Look::Running;
        }
        self.quiet += 1;
        let limit = if self.retrying {
            RETRY_LOOKS
        } else if failed {
            FAILED_LOOKS
        } else {
            QUIET_LOOKS
        };
        if frames == 0 || self.quiet < limit {
            return Look::Waiting;
        }
        self.stopped()
    }

    /// It will not come back by itself: no need to wait and see.
    fn stopped(&mut self) -> Look {
        self.quiet = 0;
        if std::mem::replace(&mut self.retrying, true) {
            Look::StillStopped
        } else {
            Look::Stopped
        }
    }
}

/// Notices that the sound goes on although an error was reported.
#[derive(Default)]
struct Hiccup {
    good: u32,
}

impl Hiccup {
    fn is_over(&mut self, look: Look, failed: bool, restarted: bool) -> bool {
        match look {
            Look::Running if failed => self.good += 1,
            Look::Waiting => {}
            _ => self.good = 0,
        }
        let over = self.good > 0 && (restarted || self.good >= GOOD_LOOKS);
        if over {
            self.good = 0;
        }
        over
    }
}

/// Gives the capture state back when its stream closes, so the next stream can carry on.
struct OnLoan {
    rt: Option<RtCapture>,
    back: Sender<RtCapture>,
}

impl Drop for OnLoan {
    fn drop(&mut self) {
        if let Some(rt) = self.rt.take() {
            let _ = self.back.send(rt);
        }
    }
}

fn build<T>(
    dev: &cpal::Device,
    cfg: &cpal::StreamConfig,
    mut loan: OnLoan,
    conv: fn(T) -> f32,
    health: Arc<CaptureHealth>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: cpal::SizedSample + Copy + Send + 'static,
{
    let mut priority = ProAudio::default();
    let trouble = priority.trouble();
    let in_use = loan
        .rt
        .as_ref()
        .map_or_else(Arc::default, |rt| Arc::clone(&rt.in_use));
    dev.build_input_stream(
        cfg,
        move |data: &[T], info: &cpal::InputCallbackInfo| {
            priority.raise();
            if let Some(rt) = loan
                .rt
                .as_mut()
                .filter(|rt| rt.in_use.load(Ordering::Acquire))
            {
                rt.check_gap(data.len(), info.timestamp());
                rt.process(data, conv);
            }
        },
        move |err| {
            trouble.lower();
            if !in_use.load(Ordering::Acquire) {
                return;
            }
            // A broken stream repeats its error thousands of times a second.
            if !health.stream_failed.load(Ordering::Relaxed) {
                crate::system::error_log::note_error("audio input error", &err);
            }
            health.report_stream_error(err.to_string());
        },
        None,
    )
}

pub(super) fn start_stream(
    dev: &OpenDevice,
    cfg: &cpal::SupportedStreamConfig,
    rt: RtCapture,
    health: &Arc<CaptureHealth>,
    back: &Sender<RtCapture>,
) -> Result<Stream, String> {
    let loan = OnLoan {
        rt: Some(rt),
        back: back.clone(),
    };
    let h = Arc::clone(health);
    // Without ASIO there is only one kind.
    #[allow(clippy::infallible_destructuring_match)]
    let dev = match &dev.kind {
        Kind::System(d) => d,
        #[cfg(all(windows, feature = "asio"))]
        Kind::Asio(_, lease) => return Ok(record_asio(lease, loan, h)),
    };
    let mut sc: cpal::StreamConfig = cfg.clone().into();
    if cfg!(any(windows, target_os = "linux")) {
        let frames = (f64::from(sc.sample_rate.0) * STALL.as_secs_f64()) as u32;
        sc.buffer_size = cpal::BufferSize::Fixed(frames);
    }
    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => build(dev, &sc, loan, conv_f32, h),
        cpal::SampleFormat::I16 => build(dev, &sc, loan, conv_i16, h),
        cpal::SampleFormat::U16 => build(dev, &sc, loan, conv_u16, h),
        cpal::SampleFormat::I32 => build(dev, &sc, loan, conv_i32, h),
        cpal::SampleFormat::U32 => build(dev, &sc, loan, conv_u32, h),
        cpal::SampleFormat::F64 => build(dev, &sc, loan, conv_f64, h),
        other => return Err(format!("Unsupported sample format: {other:?}")),
    }
    .map_err(|e| format!("Failed to open audio stream: {e}"))?;
    stream
        .play()
        .map_err(|e| format!("Failed to start audio stream: {e}"))?;
    Ok(Box::new(stream))
}

#[cfg(all(windows, feature = "asio"))]
fn record_asio(lease: &super::asio::Lease, mut loan: OnLoan, health: Arc<CaptureHealth>) -> Stream {
    let in_use = loan
        .rt
        .as_ref()
        .map_or_else(Arc::default, |rt| Arc::clone(&rt.in_use));
    let theirs = Arc::clone(&in_use);
    lease.record(
        Box::new(move |block| {
            if let Some(rt) = loan.rt.as_mut().filter(|_| theirs.load(Ordering::Acquire)) {
                rt.driver_block(block);
            }
        }),
        Box::new(move |why| {
            if in_use.load(Ordering::Acquire) {
                health.report_stream_error(why.to_owned());
                health.stream_ended.store(true, Ordering::Release);
            }
        }),
    )
}

fn restart(
    dev: &OpenDevice,
    (ch, sr): (usize, u32),
    health: &Arc<CaptureHealth>,
    (back_tx, back_rx): &(Sender<RtCapture>, Receiver<RtCapture>),
) -> Result<Stream, String> {
    let (cfg, _) = pick_config(dev, true, sr)?;
    let now = (usize::from(cfg.channels()), cfg.sample_rate().0);
    if now != (ch, sr) {
        return Err(format!(
            "it is set to {}ch @ {} Hz now: set it back to {ch}ch @ {sr} Hz, or select it again when stopped",
            now.0, now.1
        ));
    }
    let mut rt = back_rx
        .recv_timeout(Duration::from_secs(1))
        .map_err(|_| "select it again".to_owned())?;
    if dev.is_asio() {
        // Its times are exact. Other systems are measured until it is certain.
        rt.resumed();
    }
    start_stream(dev, &cfg, rt, health, back_tx)
}

const WORKER_GONE: &str =
    "the part of the recorder that takes in the sound has stopped. Select the interface again";

/// Tells the operator if the thread that keeps the input running ends by a fault: nobody else
/// would notice that the sound has stopped.
pub(super) struct ToldIfItDies(pub Arc<CaptureHealth>);

impl Drop for ToldIfItDies {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.report_stream_error(WORKER_GONE.to_owned());
        }
    }
}

/// The driver goes on delivering without its worker, so there is no other sign of it.
pub(super) fn told_if_gone(worker: &JoinHandle<()>, health: &CaptureHealth) -> bool {
    let gone = worker.is_finished();
    if gone {
        health.report_stream_error(WORKER_GONE.to_owned());
    }
    gone
}

/// Runs until `stop` fires. Afterwards the capture state is gone and the worker can finish.
pub(super) fn keep_alive(
    (stream, dev): (Stream, OpenDevice),
    (id, need): (&str, Need),
    format: (usize, u32),
    health: &Arc<CaptureHealth>,
    loans: (Sender<RtCapture>, Receiver<RtCapture>),
    worker: &JoinHandle<()>,
    stop: &Receiver<()>,
) {
    let mut known = Comeback::new(id, true, need, &dev);
    let (mut stream, mut dev) = (Some(stream), Some(dev));
    let (mut watch, mut restarted) = (StallWatch::default(), false);
    let (mut hiccup, mut why) = (Hiccup::default(), None);
    while stop.recv_timeout(WATCH_EVERY) == Err(RecvTimeoutError::Timeout) {
        if told_if_gone(worker, health) {
            continue;
        }
        let failed = health.stream_failed.load(Ordering::Relaxed);
        let look = if health.stream_ended.swap(false, Ordering::Acquire) {
            watch.stopped()
        } else {
            watch.look(health.frames_captured.load(Ordering::Relaxed), failed)
        };
        if hiccup.is_over(look, failed, restarted) {
            restarted = false;
            health.clear_stream_error();
        }
        if !matches!(look, Look::Stopped | Look::StillStopped) {
            continue;
        }
        restarted = true;
        if look == Look::Stopped {
            why = health.trouble();
        }
        // Close the old stream first: most drivers allow only one user.
        drop(stream.take());
        // Restarting the same device is quickest. If that did not help, look for it afresh.
        // An ASIO driver that has ended has to be started again in any case.
        let again = dev.take().filter(|d| look == Look::Stopped && !d.is_asio());
        let state = match again.map_or_else(|| known.find(), Ok).and_then(|d| {
            stream = Some(restart(&d, format, health, &loans)?);
            Ok(d)
        }) {
            Ok(d) => {
                dev = Some(d);
                health.was_restarted(why.take());
                "restarting it".to_owned()
            }
            Err(e) => {
                if look == Look::Stopped {
                    known.gone();
                }
                format!("trying again ({e})")
            }
        };
        if stop.try_recv() != Err(TryRecvError::Empty) {
            break; // another input was chosen meanwhile: leave its status alone
        }
        crate::system::error_log::note_error("audio input stopped", &state);
        health.report_stream_error(format!("the input stopped, {state}"));
    }
    // The stream must close before its device.
    drop(stream);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stopped_stream_is_reopened_and_a_slow_or_unstarted_one_is_not() {
        let mut w = StallWatch::default();
        assert!(
            (0..100).all(|_| w.look(0, false) == Look::Waiting),
            "never started"
        );
        let slow = |i: u64| [Look::Running, Look::Waiting].contains(&w.look(1 + i / 7, false));
        assert!((0..100).all(slow), "slow but running");
        assert_eq!(w.look(20, false), Look::Running);
        let looks: Vec<Look> = (0..29).map(|_| w.look(20, false)).collect();
        let at = |l| looks.iter().positions(l);
        assert_eq!(at(Look::Stopped), [7], "after 0.8 s");
        assert_eq!(at(Look::StillStopped), [17, 27], "then every second");
        assert_eq!(w.look(21, false), Look::Running, "it came back");
        let looks = [w.look(21, true), w.look(21, true), w.look(22, true)];
        assert_eq!(looks, [Look::Waiting, Look::Stopped, Look::Running]);
        assert_eq!(w.stopped(), Look::Stopped, "it said so itself");
        let again = (0..20).map(|_| w.look(22, true));
        assert_eq!(again.filter(|l| *l == Look::StillStopped).count(), 2);
    }

    #[test]
    fn an_error_that_did_not_stop_the_sound_is_over_soon() {
        let mut h = Hiccup::default();
        let mut on = |look, failed| h.is_over(look, failed, false);
        assert!(!on(Look::Running, false), "nothing was wrong");
        let looks = [Look::Running, Look::Waiting, Look::Running, Look::Running];
        assert_eq!(looks.map(|l| on(l, true)), [false, false, false, true]);
        assert!(!on(Look::Running, true) && !on(Look::Running, true));
        assert!(!on(Look::Stopped, true) && !on(Look::Running, true), "gone");
        assert!(h.is_over(Look::Running, true, true), "started again");
    }

    trait Positions {
        fn positions(self, l: Look) -> Vec<usize>;
    }
    impl<'a, I: Iterator<Item = &'a Look>> Positions for I {
        fn positions(self, l: Look) -> Vec<usize> {
            let hits = self.enumerate().filter(|(_, x)| **x == l);
            hits.map(|(i, _)| i).collect()
        }
    }
}
