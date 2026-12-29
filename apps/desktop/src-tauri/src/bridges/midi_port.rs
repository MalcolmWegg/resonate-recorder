//! The MIDI ports of the computer.

use std::time::Instant;

use crossbeam_channel::Sender;
use midir::{MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};

use crate::mtc_in::{lock, SharedMtc};

const CLIENT: &str = "Resonate Recorder";

/// Linux puts the numbers of the day behind the name ("X-Touch MIDI 1 24:0").
fn lasting(name: &str) -> String {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match name.rsplit_once(' ') {
        Some((front, end))
            if cfg!(target_os = "linux")
                && end
                    .split_once(':')
                    .is_some_and(|(a, b)| digits(a) && digits(b)) =>
        {
            front.to_owned()
        }
        _ => name.to_owned(),
    }
}

fn shown(mut names: Vec<String>) -> Vec<String> {
    names.retain(|n| !n.starts_with("Midi Through") && !n.starts_with(CLIENT));
    names.dedup();
    names
}

/// Inputs and outputs that are there now.
pub fn names() -> (Vec<String>, Vec<String>) {
    let inputs = MidiInput::new(CLIENT).map(|m| {
        let ports = m.ports();
        let name = |p| m.port_name(p).ok().map(|n| lasting(&n));
        ports.iter().filter_map(name).collect()
    });
    let outputs = MidiOutput::new(CLIENT).map(|m| {
        let ports = m.ports();
        let name = |p| m.port_name(p).ok().map(|n| lasting(&n));
        ports.iter().filter_map(name).collect()
    });
    (
        shown(inputs.unwrap_or_default()),
        shown(outputs.unwrap_or_default()),
    )
}

/// `keys`: for the controller. `timecode`: read right here, because its time counts.
pub fn open_input(
    wanted: &str,
    keys: Option<Sender<Vec<u8>>>,
    timecode: Option<SharedMtc>,
) -> Result<MidiInputConnection<()>, String> {
    let midi = MidiInput::new(CLIENT).map_err(|e| e.to_string())?;
    let ports = midi.ports();
    let is_it = |p: &&_| midi.port_name(p).is_ok_and(|n| lasting(&n) == wanted);
    let port = ports.iter().find(is_it);
    let port = port.ok_or_else(|| format!("{wanted} is not plugged in"))?;
    let hear = move |_, raw: &[u8], (): &mut ()| {
        match (&timecode, raw) {
            (Some(timecode), [0xF1, ..]) => {
                let now = Instant::now();
                lock(timecode).message(raw, now);
            }
            _ => {
                if let Some(keys) = &keys {
                    let _ = keys.send(raw.to_vec());
                }
            }
        }
    };
    midi.connect(port, "control", hear, ())
        .map_err(|e| format!("{wanted} does not open: {e}"))
}

pub fn open_output(wanted: &str) -> Result<MidiOutputConnection, String> {
    let midi = MidiOutput::new(CLIENT).map_err(|e| e.to_string())?;
    let ports = midi.ports();
    let is_it = |p: &&_| midi.port_name(p).is_ok_and(|n| lasting(&n) == wanted);
    let port = ports.iter().find(is_it);
    let port = port.ok_or_else(|| format!("{wanted} is not plugged in"))?;
    midi.connect(port, "feedback")
        .map_err(|e| format!("{wanted} does not open: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "linux")]
    fn a_controller_keeps_its_name_after_a_restart() {
        assert_eq!(
            lasting("X-Touch:X-Touch MIDI 1 24:0"),
            "X-Touch:X-Touch MIDI 1"
        );
        assert_eq!(lasting("nanoKONTROL2"), "nanoKONTROL2");
        assert_eq!(lasting("Desk 12"), "Desk 12");
    }
}
