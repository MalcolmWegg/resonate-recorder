//! ASIO devices, listed next to the normal Windows ones (Windows builds with `--features asio`).
//!
//! ASIO allows one loaded driver at a time, and recording and playback must share one
//! connection to it: opening the driver a second time tears down the buffers in use. So one
//! thread loads and unloads drivers, and everyone who opens the device borrows the same one.
//! That thread never ends, because a driver may stop working when the thread that loaded it does.

use super::devices::{describe_device, AudioDeviceDto};
use cpal::traits::{DeviceTrait, HostTrait};
use std::sync::{mpsc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

pub const PREFIX: &str = "ASIO: ";

type Job = Box<dyn FnOnce(&mut Driver) + Send>;

#[derive(Default)]
struct Driver {
    host: Option<cpal::Host>,
    /// The driver in use and how many borrowed it.
    open: Option<(String, cpal::Device, usize)>,
    /// Devices seen last time nothing was in use; a loaded driver hides all others.
    seen: Vec<(AudioDeviceDto, bool)>,
}

/// Keeps the driver loaded; the last one dropped unloads it.
pub struct Lease;

impl Driver {
    /// List the devices, unless one is in use: that would hide the others.
    fn look(&mut self) {
        let Some(devs) = self.host.as_ref().and_then(|h| h.devices().ok()) else {
            return;
        };
        self.seen.clear();
        for dev in devs {
            let id = format!("{PREFIX}{}", dev.name().unwrap_or_default());
            for input in [true, false] {
                if has_channels(&dev, input) {
                    let dto = describe_device(&dev, id.clone(), id.clone(), input, "Asio");
                    self.seen.push((dto, input));
                }
            }
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        run(|d| {
            if let Some((_, _, users)) = d.open.as_mut() {
                *users -= 1;
                if *users == 0 {
                    d.open = None;
                }
            }
        });
    }
}

fn run<T: Send + 'static>(f: impl FnOnce(&mut Driver) -> T + Send + 'static) -> Option<T> {
    static JOBS: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();
    let jobs = JOBS.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::spawn(move || {
            let mut d = Driver {
                host: cpal::host_from_id(cpal::HostId::Asio).ok(),
                ..Driver::default()
            };
            for job in rx {
                job(&mut d);
            }
        });
        Mutex::new(tx)
    });
    let (tx, rx) = mpsc::channel();
    jobs.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .send(Box::new(move |d| {
            let _ = tx.send(f(d));
        }))
        .ok()?;
    rx.recv().ok()
}

fn has_channels(dev: &cpal::Device, input: bool) -> bool {
    if input {
        dev.default_input_config().is_ok_and(|c| c.channels() > 0)
    } else {
        dev.default_output_config().is_ok_and(|c| c.channels() > 0)
    }
}

pub fn list(input: bool) -> Vec<AudioDeviceDto> {
    run(move |d| {
        if d.open.is_none() {
            d.look();
        }
        let wanted = d.seen.iter().filter(|(_, i)| *i == input);
        wanted.map(|(dto, _)| dto.clone()).collect()
    })
    .unwrap_or_default()
}

/// Borrow the device `id` (with [`PREFIX`]). `Err` when another ASIO device is in use.
pub fn open(id: &str, input: bool) -> Result<(cpal::Device, Lease), String> {
    // A device that was just closed may need a moment to let go of its driver.
    for _ in 0..20 {
        let id = id.to_owned();
        let got = run(move |d| {
            if d.open.is_none() {
                if d.seen.is_empty() {
                    d.look(); // the last chance to see what else there is
                }
                let name = id.strip_prefix(PREFIX).unwrap_or(&id).to_owned();
                let dev = d
                    .host
                    .as_ref()
                    .and_then(|h| h.devices().ok())
                    .and_then(|mut l| l.find(|x| x.name().is_ok_and(|n| n == name)))
                    .ok_or_else(|| format!("{id} not found or already used by another program"))?;
                d.open = Some((id.clone(), dev, 0));
            }
            let Some((_, dev, users)) = d.open.as_mut().filter(|(open, _, _)| *open == id) else {
                return Ok(None);
            };
            *users += 1;
            Ok(Some(dev.clone()))
        })
        .unwrap_or_else(|| Err("ASIO support stopped working; restart the app".to_owned()));
        if let Some(dev) = got? {
            let lease = Lease;
            if !has_channels(&dev, input) {
                return Err("This ASIO device has no channels in that direction".to_owned());
            }
            return Ok((dev, lease));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(
        "Only one ASIO device can be used at a time: pick the same one for input and output"
            .to_owned(),
    )
}
