//! Native hardware `cpal` output stream controller (`WASAPI` / `CoreAudio` / `ALSA` / `ASIO`).
//! Always boots OFF (`enabled = false`) for cart safety; quick-enabled via Tauri command.
//!
//! After a restart LTC OUT alone may come back by itself (`output_resume`).
//!
//! The `cpal::Stream` lives on its own thread (like the input stream), so no `unsafe Send`
//! is needed. A requested device that is missing is an error — audio is never silently
//! re-routed to the system default output (e.g. laptop speakers on set).

pub(crate) mod commands;

mod opening;
pub(crate) use opening::Carry;
use opening::{live_message, OpenOutput, OutputJob};

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use crate::audio::bus_matrix::{OutputBusMixer, OutputMatrixStateDto, TrackMixSendPatchDto};
use crate::cart::engine_bridge::DesktopEngine;
use crate::playback::play_mix::PlayMix;
use crate::playback::play_out::PlayTo;

/// Live input blocks for the bus mixer: `(interleaved samples, channels, sample rate)`.
pub type LiveBusRx = crossbeam_channel::Receiver<crate::audio::audio_io::LiveSound>;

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
#[path = "audio_output_tests.rs"]
mod tests;
