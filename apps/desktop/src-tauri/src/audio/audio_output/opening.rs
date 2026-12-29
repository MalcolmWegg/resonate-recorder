//! Opening the output device on its own thread.

use super::LiveBusRx;
use crate::audio::audio_io::comeback::Comeback;
use crate::audio::audio_io::keep_alive::{Look, StallWatch, WATCH_EVERY};
use crate::audio::audio_io::{
    default_output, find_device, open_out_stream, open_timeout, pick_config, Need, OpenDevice,
    Stream,
};
use crate::audio::bus_matrix::OutputBusMixer;
use crate::playback::play_mix::PlayMix;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

/// Sign of life of an output stream.
#[derive(Default)]
pub(super) struct Pulse {
    /// Blocks played so far.
    played: AtomicU64,
    failed: AtomicBool,
}

/// Render state owned by the output callback.
pub(super) struct RtRender {
    pub(super) mixer: Arc<Mutex<OutputBusMixer>>,
    pub(super) play: Arc<Mutex<PlayMix>>,
    pub(super) rx: Option<LiveBusRx>,
    pub(super) channels: usize,
    pub(super) sample_rate: u32,
}

/// Meters, settings and the timecode clock each hold the mixer for a few microseconds. Wait
/// for them: a silent block instead would tear a hole in LTC OUT and click in the headphones.
pub(super) fn wait_for<T>(mixer: &Mutex<T>, patience: Duration) -> Option<MutexGuard<'_, T>> {
    let started = Instant::now();
    for tries in 0_u32.. {
        match mixer.try_lock() {
            Ok(g) => return Some(g),
            Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(TryLockError::WouldBlock) if started.elapsed() > patience => break,
            // Whoever holds it may need this processor to finish.
            Err(TryLockError::WouldBlock) if tries > 100 => {
                std::thread::sleep(Duration::from_micros(100));
            }
            Err(TryLockError::WouldBlock) => std::thread::yield_now(),
        }
    }
    None
}

pub(super) fn live_message(
    ltc_only: bool,
    name: &str,
    channels: usize,
    sample_rate: u32,
) -> String {
    if ltc_only {
        format!("LTC OUT is back on {name} after the restart. Other outputs are OFF: click HW OUT")
    } else {
        format!("LIVE HW OUT: {name} ({channels}ch @ {sample_rate} Hz)")
    }
}

pub(super) struct Opened {
    /// Declared before `dev`, so the stream closes before its device.
    _stream: Stream,
    dev: OpenDevice,
    name: String,
    channels: usize,
    sample_rate: u32,
}

/// An output alone starts an ASIO device at the rate of the session.
pub(super) fn at_rate(rate: u32) -> Need {
    Need {
        rate: Some(rate),
        both: false,
    }
}

/// Open and start the output `wanted`, or the system default. `known` saves looking for it.
pub(super) fn open_output(
    wanted: Option<&str>,
    known: Option<OpenDevice>,
    session_rate: u32,
    (mixer, play): (&Arc<Mutex<OutputBusMixer>>, &Arc<Mutex<PlayMix>>),
    rx: &Option<LiveBusRx>,
    pulse: &Arc<Pulse>,
) -> Result<Opened, String> {
    let dev = match (known, wanted) {
        (Some(d), _) => d,
        (None, Some(id)) => find_device(id, false, at_rate(session_rate))
            .map_err(|e| format!("{e} — HW OUT left OFF (no fallback to system default)"))?,
        (None, None) => default_output().ok_or("No output device available")?,
    };
    let name = match wanted {
        Some(id) => id.to_owned(),
        None => dev.name().unwrap_or_else(|| "Output".into()),
    };
    // At the rate of the inputs: an interface usually has one clock for both directions.
    let (cfg, _) = pick_config(&dev, false, session_rate)?;
    let channels = cfg.channels() as usize;
    let sample_rate = cfg.sample_rate().0;
    // What waited here since the outputs were last on is old, and would be heard first.
    if let Some(rx) = rx {
        while rx.try_recv().is_ok() {}
    }
    let mut rt = RtRender {
        mixer: Arc::clone(mixer),
        play: Arc::clone(play),
        rx: rx.clone(),
        channels,
        sample_rate,
    };
    let (alive, broken) = (Arc::clone(pulse), Arc::clone(pulse));
    let stream = open_out_stream(
        &dev,
        &cfg,
        move |block, latency| {
            alive.played.fetch_add(1, Ordering::Relaxed);
            rt.render_f32(block, latency);
        },
        move |err| {
            // A broken stream repeats its error thousands of times a second.
            if !broken.failed.swap(true, Ordering::Relaxed) {
                crate::system::error_log::note_error("audio output stream", err);
            }
        },
    )?;
    Ok(Opened {
        _stream: stream,
        dev,
        name,
        channels,
        sample_rate,
    })
}

/// What an opened output may carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Carry {
    Everything,
    /// After a restart: timecode goes out again, sound waits for the operator.
    LtcOnly,
}

pub(super) struct OpenOutput {
    pub(super) name: String,
    pub(super) channels: usize,
    pub(super) sample_rate: u32,
    /// The stream closes when this is used or dropped.
    pub(super) stop_tx: Sender<()>,
}

pub(super) struct OutputJob {
    pub(super) wanted: Option<String>,
    pub(super) session_rate: u32,
    pub(super) mixer: Arc<Mutex<OutputBusMixer>>,
    pub(super) play: Arc<Mutex<PlayMix>>,
    pub(super) rx: Option<LiveBusRx>,
    pub(super) turn: u64,
}

impl RtRender {
    pub(super) fn render_f32(&mut self, dst: &mut [f32], latency: Duration) {
        let block = dst.len() as f64 / (self.channels * self.sample_rate.max(1) as usize) as f64;
        if let Some(mut g) = wait_for(&self.mixer, Duration::from_secs_f64(block / 2.0)) {
            if let Some(ref rx) = self.rx {
                for (chunk, in_ch, in_sr) in rx.try_iter() {
                    g.push_live_input_at(&chunk, in_ch, in_sr);
                }
            }
            g.begin_ltc_block(Instant::now(), latency);
            g.render_live_block(dst, self.channels, self.sample_rate);
        } else {
            dst.fill(0.0);
        }
        if let Some(mut p) = wait_for(&self.play, Duration::from_secs_f64(block / 8.0)) {
            p.add_to(dst, self.channels, self.sample_rate);
        }
    }
}

impl OutputJob {
    /// Open the output on a thread of its own, which then keeps it running.
    pub(super) fn run(self) -> Result<OpenOutput, String> {
        let Self {
            wanted,
            session_rate,
            mixer,
            play,
            rx,
            ..
        } = self;
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(String, usize, u32), String>>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();

        let limit = open_timeout(wanted.as_deref().unwrap_or_default());
        std::thread::spawn(move || {
            let pulse = Arc::new(Pulse::default());
            let into = (&mixer, &play);
            let wanted = wanted.as_deref();
            let first = match open_output(wanted, None, session_rate, into, &rx, &pulse) {
                Ok(o) => o,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            let mut shape = (first.channels, first.sample_rate);
            let name = first.name.clone();
            if ready_tx
                .send(Ok((name.clone(), first.channels, first.sample_rate)))
                .is_err()
            {
                return;
            }
            let mut known = Comeback::new(&name, false, at_rate(session_rate), &first.dev);
            // Keep it running: open it again when the sound card stops taking audio.
            let mut open = Some(first);
            let mut watch = StallWatch::default();
            while stop_rx.recv_timeout(WATCH_EVERY) == Err(RecvTimeoutError::Timeout) {
                let look = watch.look(
                    pulse.played.load(Ordering::Relaxed),
                    pulse.failed.load(Ordering::Relaxed),
                );
                if !matches!(look, Look::Stopped | Look::StillStopped) {
                    continue;
                }
                // Restarting the same device is quickest. If that did not help, find it afresh,
                // and always a driver of ASIO: that has ended.
                let dev = open.take().map(|o| o.dev);
                pulse.failed.store(false, Ordering::Relaxed);
                let again = dev
                    .filter(|d| look == Look::Stopped && !d.is_asio())
                    .map_or_else(|| known.find(), Ok);
                let again = again.and_then(|d| {
                    open_output(Some(&known.id), Some(d), session_rate, into, &rx, &pulse)
                });
                let msg = match again {
                    Ok(o) => {
                        if shape != (o.channels, o.sample_rate) {
                            shape = (o.channels, o.sample_rate);
                            if let Ok(mut p) = play.lock() {
                                p.end_streams();
                            }
                        }
                        let ltc_only = mixer.lock().is_ok_and(|g| g.state.ltc_only);
                        let msg = live_message(ltc_only, &o.name, o.channels, o.sample_rate);
                        open = Some(o);
                        msg
                    }
                    Err(e) => {
                        if look == Look::Stopped {
                            known.gone();
                        }
                        format!("HW OUT stopped, trying again: {e}")
                    }
                };
                if stop_rx.try_recv() != Err(TryRecvError::Empty) {
                    break; // switched off meanwhile: leave its status alone
                }
                crate::system::error_log::note_error("audio output stopped", &msg);
                if let Ok(mut g) = mixer.lock() {
                    if let Some(o) = &open {
                        // It may come back with another rate or fewer channels.
                        g.configure_sample_rate(o.sample_rate);
                        g.state.output_channels = o.channels as u16;
                        g.state.selected_device_id = Some(format!("out:{}", o.name));
                        g.state.selected_device_name = o.name.clone();
                    }
                    g.state.live_stream_active = open.is_some();
                    g.state.status_message = msg;
                }
            }
        });

        match ready_rx.recv_timeout(limit) {
            Ok(Ok((name, channels, sample_rate))) => Ok(OpenOutput {
                name,
                channels,
                sample_rate,
                stop_tx,
            }),
            Ok(Err(msg)) => Err(msg),
            Err(_) => Err("Timed out opening output stream".into()),
        }
    }
}
