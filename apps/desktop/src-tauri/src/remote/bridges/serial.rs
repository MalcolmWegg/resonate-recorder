//! A serial port with footswitches on its input pins, or a small controller behind it.

use std::io::ErrorKind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use rr_control::{
    encode_tally_frame, parse_serial_command_line, ControlAction, GpioController, GpioPin,
};
use serialport::SerialPort;

use super::{Health, SerialSettings};

/// Also how often the pins are looked at.
const WAIT: Duration = Duration::from_millis(10);
const TRY_AGAIN: Duration = Duration::from_secs(2);
const LONGEST_LINE: usize = 64;

type Change<'a> = &'a dyn Fn(&mut Health);

/// Recording, SLATE and PRIVATE LINE, for the lamps.
pub type Tally = (bool, bool, bool);

pub fn names() -> Vec<String> {
    let ports = serialport::available_ports().unwrap_or_default();
    ports.into_iter().map(|p| p.port_name).collect()
}

/// A port that is being watched, until this is dropped.
pub struct Watched {
    stop: Arc<AtomicBool>,
    pub tally: Arc<Mutex<Tally>>,
    pub health: Arc<Mutex<Health>>,
}

impl Drop for Watched {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Opening may take long (Bluetooth ports do), so all of it happens in a thread of its own.
pub fn watch(settings: SerialSettings, to: Sender<ControlAction>) -> Result<Watched, String> {
    let name = settings.port.clone().ok_or("choose a port")?;
    let here = Watched {
        stop: Arc::new(AtomicBool::new(false)),
        tally: Arc::default(),
        health: Arc::default(),
    };
    let (stop, tally, health) = (
        Arc::clone(&here.stop),
        Arc::clone(&here.tally),
        Arc::clone(&here.health),
    );
    let tell = move |f: &dyn Fn(&mut Health)| {
        if let Ok(mut h) = health.lock() {
            f(&mut h);
        }
    };
    let run = move || {
        while !stop.load(Ordering::SeqCst) {
            let mut pins = GpioController::new(settings.pins.clone());
            let ended = open(&name, settings.baud).and_then(|mut port| {
                tell(&|h| (h.connected, h.problem) = (true, None));
                super::or_failed(|| follow(port.as_mut(), &mut pins, &to, &stop, &tally, &tell))
            });
            // Nobody holds a switch any more.
            pins.let_go().into_iter().for_each(|a| drop(to.send(a)));
            if let Err(e) = ended {
                tell(&|h| (h.connected, h.problem) = (false, Some(e.clone())));
                let since = Instant::now();
                while since.elapsed() < TRY_AGAIN && !stop.load(Ordering::SeqCst) {
                    std::thread::sleep(WAIT);
                }
            }
        }
    };
    std::thread::Builder::new()
        .name("cart-serial".into())
        .spawn(run)
        .map_err(|e| e.to_string())?;
    Ok(here)
}

fn open(name: &str, baud: u32) -> Result<Box<dyn SerialPort>, String> {
    let mut port = serialport::new(name, baud)
        .timeout(WAIT)
        .open()
        .map_err(|e| format!("{name} does not open: {e}"))?;
    // A footswitch lies between one of these and an input pin.
    let _ = port.write_data_terminal_ready(true);
    let _ = port.write_request_to_send(true);
    // The pins settle.
    std::thread::sleep(WAIT * 5);
    Ok(port)
}

fn follow(
    port: &mut dyn SerialPort,
    pins: &mut GpioController,
    to: &Sender<ControlAction>,
    stop: &AtomicBool,
    tally: &Mutex<Tally>,
    tell: &dyn Fn(Change<'_>),
) -> Result<(), String> {
    let began = Instant::now();
    let (mut line, mut told, mut buf) = (Vec::new(), None, [0u8; 64]);
    let do_it = |what: &str, action: ControlAction| {
        tell(&|h| h.heard = Some(what.to_owned()));
        let _ = to.send(action);
    };
    while !stop.load(Ordering::SeqCst) {
        let now = tally.lock().map(|t| *t).unwrap_or_default();
        if told != Some(now) {
            let text = encode_tally_frame(now.0, now.1, now.2);
            // A plain adapter with footswitches has nobody who reads this.
            let _ = port.write(text.as_bytes());
            told = Some(now);
        }
        match port.read(&mut buf) {
            Ok(0) => std::thread::sleep(WAIT),
            Ok(n) => {
                for byte in &buf[..n] {
                    if matches!(byte, b'\n' | b'\r') {
                        let text = String::from_utf8_lossy(&line).into_owned();
                        if let Some(action) = parse_serial_command_line(&text) {
                            do_it(text.trim(), action);
                        }
                        line.clear();
                    } else if line.len() < LONGEST_LINE {
                        line.push(*byte);
                    }
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(e) => return Err(format!("the port is gone: {e}")),
        }
        let ms = began.elapsed().as_millis() as u64;
        for (pin, high, name) in [
            (GpioPin::Cts, port.read_clear_to_send(), "CTS"),
            (GpioPin::Dsr, port.read_data_set_ready(), "DSR"),
            (GpioPin::Dcd, port.read_carrier_detect(), "DCD"),
            (GpioPin::Ri, port.read_ring_indicator(), "RI"),
        ] {
            // Some ports have no pins. They can still have a controller that sends lines.
            if let Some(action) = high.ok().and_then(|high| pins.update_pin(pin, high, ms)) {
                do_it(name, action);
            }
        }
    }
    Ok(())
}
