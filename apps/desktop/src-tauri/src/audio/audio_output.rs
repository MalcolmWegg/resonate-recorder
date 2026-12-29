//! Native hardware `cpal` output stream controller (`WASAPI` / `CoreAudio` / `ALSA` / `ASIO`).
//! Always boots OFF (`enabled = false`) for cart safety; quick-enabled via Tauri command.
//!
//! After a restart LTC OUT alone may come back by itself (`output_resume`).
//!
//! The `cpal::Stream` lives on its own thread (like the input stream), so no `unsafe Send`
//! is needed. A requested device that is missing is an error — audio is never silently
//! re-routed to the system default output (e.g. laptop speakers on set).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use tauri::State;

use crate::audio::audio_io::comeback::Comeback;
use crate::audio::audio_io::keep_alive::{Look, StallWatch, WATCH_EVERY};
use crate::audio::audio_io::{
    default_output, enumerate_devices, find_device, open_out_stream, open_timeout, pick_config,
    AudioDeviceDto, Need, OpenDevice, Stream,
};
use crate::audio::bus_matrix::{
    OutputBusMixer, OutputBusOptionsPatchDto, OutputMatrixStateDto, TrackMixSendPatchDto,
};
use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::DesktopEngine;
use crate::playback::play_mix::PlayMix;
use crate::playback::play_out::PlayTo;

/// Live input blocks for the bus mixer: `(interleaved samples, channels, sample rate)`.
pub type LiveBusRx = crossbeam_channel::Receiver<(Vec<f32>, usize, u32)>;

pub struct LiveAudioOutput {
    pub mixer: Arc<Mutex<OutputBusMixer>>,
    /// Takes and songs that are played together with the buses.
    pub(crate) play: Arc<Mutex<PlayMix>>,
    pub(crate) play_to: PlayTo,
    live_rx: Option<LiveBusRx>,
    stop_tx: Option<Sender<()>>,
    /// Counts openings and closings, so a slow opening cannot undo a newer choice.
    turn: u64,
    /// LTC OUT was running when the app stopped and is not back yet (`output_resume`).
    pub(crate) ltc_waiting: bool,
}

/// Sign of life of an output stream.
#[derive(Default)]
struct Pulse {
    /// Blocks played so far.
    played: AtomicU64,
    failed: AtomicBool,
}

/// Render state owned by the output callback.
struct RtRender {
    mixer: Arc<Mutex<OutputBusMixer>>,
    play: Arc<Mutex<PlayMix>>,
    rx: Option<LiveBusRx>,
    channels: usize,
    sample_rate: u32,
}

/// Meters, settings and the timecode clock each hold the mixer for a few microseconds. Wait
/// for them: a silent block instead would tear a hole in LTC OUT and click in the headphones.
fn wait_for<T>(mixer: &Mutex<T>, patience: Duration) -> Option<MutexGuard<'_, T>> {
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

impl RtRender {
    fn render_f32(&mut self, dst: &mut [f32], latency: Duration) {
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

fn live_message(ltc_only: bool, name: &str, channels: usize, sample_rate: u32) -> String {
    if ltc_only {
        format!("LTC OUT is back on {name} after the restart. Other outputs are OFF: click HW OUT")
    } else {
        format!("LIVE HW OUT: {name} ({channels}ch @ {sample_rate} Hz)")
    }
}

struct Opened {
    /// Declared before `dev`, so the stream closes before its device.
    _stream: Stream,
    dev: OpenDevice,
    name: String,
    channels: usize,
    sample_rate: u32,
}

/// An output alone starts an ASIO device at the rate of the session.
fn at_rate(rate: u32) -> Need {
    Need {
        rate: Some(rate),
        both: false,
    }
}

/// Open and start the output `wanted`, or the system default. `known` saves looking for it.
fn open_output(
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

struct OpenOutput {
    name: String,
    channels: usize,
    sample_rate: u32,
    /// The stream closes when this is used or dropped.
    stop_tx: Sender<()>,
}

struct OutputJob {
    wanted: Option<String>,
    session_rate: u32,
    mixer: Arc<Mutex<OutputBusMixer>>,
    play: Arc<Mutex<PlayMix>>,
    rx: Option<LiveBusRx>,
    turn: u64,
}

impl OutputJob {
    /// Open the output on a thread of its own, which then keeps it running.
    fn run(self) -> Result<OpenOutput, String> {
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

impl LiveAudioOutput {
    pub fn new(track_count: usize) -> Self {
        Self {
            mixer: Arc::new(Mutex::new(OutputBusMixer::new(track_count))),
            play: Arc::default(),
            play_to: PlayTo::default(),
            live_rx: None,
            stop_tx: None,
            turn: 0,
            ltc_waiting: false,
        }
    }

    /// Something failed while it held the outputs. The sound goes on, but until this is done
    /// no key for the outputs would work any more.
    pub(crate) fn unlock_again(&self) {
        if self.mixer.is_poisoned() {
            self.mixer.clear_poison();
        }
        if self.play.is_poisoned() {
            self.play.clear_poison();
        }
    }

    pub fn set_live_rx(&mut self, rx: LiveBusRx) {
        self.live_rx = Some(rx);
    }

    pub fn snapshot(&self) -> OutputMatrixStateDto {
        self.mixer
            .lock()
            .map(|g| g.state.clone())
            .unwrap_or_else(|_| OutputBusMixer::new(16).state)
    }

    fn with_state(&self, f: impl FnOnce(&mut OutputBusMixer)) -> OutputMatrixStateDto {
        if let Ok(mut g) = self.mixer.lock() {
            f(&mut g);
            return g.state.clone();
        }
        self.snapshot()
    }

    /// Close the output and forget any that is still opening.
    fn close(&mut self, status: &str) -> OutputMatrixStateDto {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        self.turn += 1;
        if let Ok(mut p) = self.play.lock() {
            p.clear();
        }
        self.with_state(|g| {
            g.state.enabled = false;
            g.state.ltc_only = false;
            g.state.live_stream_active = false;
            g.state.slate_active = false;
            g.state.private_line_active = false;
            g.state.status_message = status.into();
        })
    }

    pub fn turn_off(&mut self) -> OutputMatrixStateDto {
        self.ltc_waiting = false;
        self.close("Hardware outputs OFF (safe boot — click HW OUT to enable)");
        self.with_state(|g| g.state.selected_device_name = "OFF (Safe Boot)".into())
    }

    /// LTC OUT is already running on `device_id` after a restart: let the other buses join it,
    /// without a break in the timecode.
    fn join_ltc(&mut self, device_id: Option<&str>) -> Option<OutputMatrixStateDto> {
        let now = self.snapshot();
        let same = device_id.is_none() || device_id == now.selected_device_id.as_deref();
        (now.ltc_only && same).then(|| {
            self.with_state(|g| {
                g.state.ltc_only = false;
                g.state.enabled = true;
                g.state.status_message = live_message(
                    false,
                    &g.state.selected_device_name,
                    g.state.output_channels as usize,
                    g.state.sample_rate,
                );
            })
        })
    }

    /// Close what is open and say how to open `device_id` (`None` = the system default).
    fn prepare(&mut self, device_id: Option<&str>, session_rate: u32) -> OutputJob {
        self.close("Opening the output...");
        OutputJob {
            wanted: device_id.map(|id| id.strip_prefix("out:").unwrap_or(id).to_owned()),
            session_rate,
            mixer: Arc::clone(&self.mixer),
            play: Arc::clone(&self.play),
            rx: self.live_rx.clone(),
            turn: self.turn,
        }
    }

    fn install(
        &mut self,
        turn: u64,
        res: Result<OpenOutput, String>,
        carry: Carry,
    ) -> Result<OutputMatrixStateDto, String> {
        if turn != self.turn {
            // Something newer was chosen meanwhile; dropping `res` closes the stream again.
            return Ok(self.snapshot());
        }
        match res {
            Ok(o) => {
                self.stop_tx = Some(o.stop_tx);
                self.ltc_waiting = false;
                Ok(self.with_state(|g| {
                    // Not before: an opening that comes too late must not touch the running one.
                    g.configure_sample_rate(o.sample_rate);
                    g.state.enabled = carry == Carry::Everything;
                    g.state.ltc_only = carry == Carry::LtcOnly;
                    g.state.live_stream_active = true;
                    g.state.selected_device_id = Some(format!("out:{}", o.name));
                    g.state.selected_device_name = o.name.clone();
                    g.state.output_channels = o.channels as u16;
                    g.state.status_message =
                        live_message(g.state.ltc_only, &o.name, o.channels, o.sample_rate);
                }))
            }
            Err(msg) => {
                self.with_state(|g| g.state.status_message = msg.clone());
                Err(msg)
            }
        }
    }
}

/// Open an output while the engine keeps running: finding and starting a device takes up to
/// 3 s, and the timecode, meters and recorder must not wait for it.
pub(crate) fn turn_on(
    shared: &Mutex<DesktopEngine>,
    device_id: Option<&str>,
    carry: Carry,
) -> Result<OutputMatrixStateDto, String> {
    let lock = || shared.lock().map_err(|_| "engine lock poisoned".to_owned());
    let job = {
        let mut g = lock()?;
        if carry == Carry::LtcOnly && !g.audio_out.ltc_waiting {
            return Ok(g.audio_out.snapshot()); // the operator chose something else meanwhile
        }
        if carry == Carry::Everything {
            if let Some(state) = g.audio_out.join_ltc(device_id) {
                return Ok(state);
            }
        }
        let rate = if g.audio.live_active {
            g.audio.active_sample_rate
        } else {
            g.state.sample_rate
        };
        // Until timecode is back, a second restart has to know it still is not.
        g.audio_out.ltc_waiting &= carry == Carry::LtcOnly;
        g.audio_out.prepare(device_id, rate)
    };
    let turn = job.turn;
    let res = job.run();
    lock()?.audio_out.install(turn, res, carry)
}

#[tauri::command]
pub async fn list_output_devices() -> Result<Vec<AudioDeviceDto>, String> {
    tauri::async_runtime::spawn_blocking(|| enumerate_devices(false, "out:"))
        .await
        .map_err(|e| format!("list_output_devices join error: {e}"))
}

#[tauri::command]
pub fn get_output_matrix_state(
    engine: State<'_, SharedEngine>,
) -> Result<OutputMatrixStateDto, String> {
    let eng = crate::system::stay_alive::lock(&engine.0);
    Ok(eng.audio_out.snapshot())
}

#[tauri::command]
pub async fn set_hardware_output_enabled(
    engine: State<'_, SharedEngine>,
    enabled: bool,
    device_id: Option<String>,
) -> Result<OutputMatrixStateDto, String> {
    let eng = Arc::clone(&engine.0);
    tauri::async_runtime::spawn_blocking(move || {
        let lock = || eng.lock().map_err(|_| "engine lock poisoned".to_owned());
        lock()?.clear_banner(crate::audio::output_resume::BANNER_LTC_OUT);
        if !enabled {
            return Ok(lock()?.audio_out.turn_off());
        }
        // The screen shows why it failed and reads the real state again.
        turn_on(&eng, device_id.as_deref(), Carry::Everything)
    })
    .await
    .map_err(|e| format!("set_hardware_output_enabled join error: {e}"))?
}

#[tauri::command]
pub fn set_bus_output_route(
    engine: State<'_, SharedEngine>,
    bus_index: usize,
    physical_channel: u16,
) -> Result<OutputMatrixStateDto, String> {
    let eng = crate::system::stay_alive::lock(&engine.0);
    if let Ok(mut g) = eng.audio_out.mixer.lock() {
        g.set_bus_route(bus_index, physical_channel);
    }
    Ok(eng.audio_out.snapshot())
}

#[tauri::command]
pub fn set_output_bus_options(
    engine: State<'_, SharedEngine>,
    patch: OutputBusOptionsPatchDto,
) -> Result<OutputMatrixStateDto, String> {
    let mut eng = crate::system::stay_alive::lock(&engine.0);
    if let Ok(mut g) = eng.audio_out.mixer.lock() {
        g.apply_options(&patch);
    }
    if let Some(on) = patch.slate_on_tracks {
        eng.audio.talkback.slate_on_all(on);
    }
    if patch.ltc_out_enabled == Some(false) {
        eng.stop_resumed_ltc();
    }
    Ok(eng.audio_out.snapshot())
}

#[tauri::command]
pub fn set_track_mix_send(
    engine: State<'_, SharedEngine>,
    patch: TrackMixSendPatchDto,
) -> Result<OutputMatrixStateDto, String> {
    let mut eng = crate::system::stay_alive::lock(&engine.0);
    eng.set_mix_send(&patch)?;
    Ok(eng.audio_out.snapshot())
}

impl DesktopEngine {
    /// Fader, pan, mute and sends of one track, from the screen or a remote control.
    pub(crate) fn set_mix_send(&mut self, patch: &TrackMixSendPatchDto) -> Result<(), String> {
        let track = self.state.tracks.get_mut(patch.index);
        let track = track.ok_or_else(|| format!("there is no track {}", patch.index + 1))?;
        if let Some(on) = patch.mute {
            track.mute = on; // what the track list shows, also after a reload
        }
        if let Ok(mut g) = self.audio_out.mixer.lock() {
            g.apply_track_send(patch);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(name: &str, channels: usize, sample_rate: u32) -> Result<OpenOutput, String> {
        let (stop_tx, _) = mpsc::channel();
        Ok(OpenOutput {
            name: name.into(),
            channels,
            sample_rate,
            stop_tx,
        })
    }

    #[test]
    fn the_mixer_runs_at_the_rate_of_the_output_that_is_on() {
        let mut o = LiveAudioOutput::new(16);
        let slow = o.prepare(Some("out:Bluetooth"), 48_000).turn;
        let chosen = o.prepare(Some("out:Dante"), 48_000).turn;
        let on = o
            .install(chosen, opened("Dante", 8, 96_000), Carry::Everything)
            .expect("on");
        assert_eq!((on.sample_rate, on.output_channels), (96_000, 8));
        // The device given up earlier opens after all.
        let after = o
            .install(slow, opened("Bluetooth", 2, 44_100), Carry::Everything)
            .expect("ignored");
        assert_eq!((after.sample_rate, after.output_channels), (96_000, 8));
        assert_eq!(after.selected_device_name, "Dante");
    }

    #[test]
    fn a_one_channel_output_has_no_second_output() {
        let mut o = LiveAudioOutput::new(16);
        let turn = o.prepare(None, 48_000).turn;
        let on = o
            .install(turn, opened("Mono", 1, 48_000), Carry::Everything)
            .expect("on");
        assert_eq!(on.output_channels, 1);
    }

    #[test]
    fn timecode_coming_back_never_undoes_a_newer_choice() {
        let shared = Mutex::new(DesktopEngine::new());
        let turn = shared.lock().expect("engine").audio_out.turn;
        // Nothing is waiting any more: the operator clicked HW OUT or LTC OUT a moment ago.
        assert!(turn_on(&shared, Some("out:gone"), Carry::LtcOnly).is_ok());
        assert_eq!(shared.lock().expect("engine").audio_out.turn, turn);
    }

    #[test]
    fn a_busy_mixer_never_silences_a_block() {
        let mixer = Arc::new(Mutex::new(OutputBusMixer::new(16)));
        if let Ok(mut g) = mixer.lock() {
            // Outputs on, with a slate tone, so every block must carry sound.
            g.state.enabled = true;
            g.state.slate_active = true;
        }
        let mut rt = RtRender {
            mixer: Arc::clone(&mixer),
            play: Arc::default(),
            rx: None,
            channels: 8,
            sample_rate: 48_000,
        };
        let mut silent = 0;
        for _ in 0..20 {
            // The block comes due while someone holds the mixer, who lets go 3 ms later.
            let (held_tx, held) = mpsc::channel();
            let holder = {
                let mixer = Arc::clone(&mixer);
                std::thread::spawn(move || {
                    let guard = mixer.lock();
                    let _ = held_tx.send(());
                    std::thread::sleep(Duration::from_millis(3));
                    drop(guard);
                })
            };
            held.recv().expect("mixer held");
            let mut block = vec![0.0_f32; 8 * 9_600];
            rt.render_f32(&mut block, Duration::ZERO);
            silent += usize::from(block.iter().all(|s| *s == 0.0));
            holder.join().expect("holder");
        }
        assert_eq!(silent, 0, "of 20 blocks");
    }
}
