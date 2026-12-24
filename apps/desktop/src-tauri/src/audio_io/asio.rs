//! ASIO devices, listed next to the normal Windows ones (Windows builds with `--features asio`).
//!
//! ASIO allows one loaded driver at a time, and recording and playback must share one
//! connection to it: opening the driver a second time tears down the buffers in use. So one
//! thread loads and unloads drivers, and everyone who opens the device borrows the same one.
//! That thread never ends, because a driver may stop working when the thread that loaded it does.
//! No driver is loaded here before it has passed its trial (`driver_trial`).

use super::devices::AudioDeviceDto;
use super::driver_trial::{self, may_load, Found, Trial};
use cpal::traits::{DeviceTrait, HostTrait};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

pub const PREFIX: &str = "ASIO: ";
/// Starts this program to try out one driver and nothing else.
pub const FLAG: &str = "--try-asio-driver";
/// A sound driver that needs longer to say what it has is not fit for a recording.
const LIMIT: Duration = Duration::from_secs(8);

type Job = Box<dyn FnOnce(&mut Driver) + Send>;

#[derive(Default)]
struct Driver {
    host: Option<cpal::Host>,
    /// The driver in use and how many borrowed it.
    open: Option<(String, cpal::Device, usize)>,
}

/// Every driver as it did in its trial, in the order Windows gives them.
#[derive(Default)]
struct Known {
    drivers: Vec<(String, Trial)>,
    at: Option<Instant>,
}

/// Input and output are listed right after each other: one trial does for both.
const FRESH: Duration = Duration::from_secs(5);
/// Longer than any driver may take to open or close.
const PATIENCE: Duration = Duration::from_secs(15);

/// Also keeps drivers from being tried while one is being opened.
fn known() -> MutexGuard<'static, Known> {
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    KNOWN
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

impl Known {
    /// Try all drivers again, unless one is in use: that would disturb it. One that crashed or
    /// hung gets no second chance until the app is started again.
    fn refresh(&mut self) {
        if self.at.is_some_and(|t| t.elapsed() < FRESH) || run(|d| d.open.is_some()) != Some(false)
        {
            return;
        }
        let names = run(|_| asio_sys::Asio::new().driver_names()).unwrap_or_default();
        let before = std::mem::take(&mut self.drivers);
        self.drivers = names
            .into_iter()
            .map(|name| {
                let bad = before
                    .iter()
                    .find(|(n, t)| *n == name && t.is_dangerous())
                    .map(|(_, t)| t.clone());
                let trial = bad.unwrap_or_else(|| try_out(&name));
                (name, trial)
            })
            .collect();
        self.at = Some(Instant::now());
    }
}

fn try_out(name: &str) -> Trial {
    use std::os::windows::process::CommandExt;
    let Ok(me) = std::env::current_exe() else {
        return Trial::NotThere;
    };
    let mut cmd = std::process::Command::new(me);
    // CREATE_NO_WINDOW
    cmd.args([FLAG, name]).creation_flags(0x0800_0000);
    let trial = driver_trial::try_driver(cmd, LIMIT);
    eprintln!("resonate-desktop: ASIO driver {name}: {trial:?}");
    trial
}

/// The other side of [`try_out`]: what this program does when it is started with the flag.
pub fn on_trial(name: &str) -> String {
    use asio_sys::AsioSampleType::{ASIOSTFloat32LSB, ASIOSTInt16LSB, ASIOSTInt32LSB};
    use windows_sys::Win32::System::Diagnostics::Debug as dbg;
    // SAFETY: only sets flags of this process: crash quietly, without a window that waits.
    unsafe { dbg::SetErrorMode(dbg::SEM_FAILCRITICALERRORS | dbg::SEM_NOGPFAULTERRORBOX) };
    let asio = asio_sys::Asio::new();
    let found = asio.load_driver(name).ok().and_then(|d| {
        let ch = d.channels().ok()?;
        let readable = |t| matches!(t, ASIOSTFloat32LSB | ASIOSTInt16LSB | ASIOSTInt32LSB);
        let (ins, outs) = (d.input_data_type(), d.output_data_type());
        Some(Found {
            inputs: u16::try_from(ch.ins).unwrap_or(0),
            outputs: u16::try_from(ch.outs).unwrap_or(0),
            sample_rate: d.sample_rate().ok()? as u32,
            readable: (ch.ins == 0 || ins.is_ok_and(readable))
                && (ch.outs == 0 || outs.is_ok_and(readable)),
        })
    });
    driver_trial::answer(found.as_ref())
}

/// Keeps the driver loaded; the last one dropped unloads it.
pub struct Lease;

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

/// Do `f` on the driver thread. `None`: a driver has not come back, now or earlier.
fn run<T: Send + 'static>(f: impl FnOnce(&mut Driver) -> T + Send + 'static) -> Option<T> {
    static STUCK: AtomicBool = AtomicBool::new(false);
    if STUCK.load(Ordering::Relaxed) {
        return None;
    }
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
    let got = rx.recv_timeout(PATIENCE);
    STUCK.fetch_or(got.is_err(), Ordering::Relaxed);
    got.ok()
}

fn has_channels(dev: &cpal::Device, input: bool) -> bool {
    if input {
        dev.default_input_config().is_ok_and(|c| c.channels() > 0)
    } else {
        dev.default_output_config().is_ok_and(|c| c.channels() > 0)
    }
}

pub fn list(input: bool) -> Vec<AudioDeviceDto> {
    let mut known = known();
    known.refresh();
    let ready = known.drivers.iter().filter_map(|(name, trial)| {
        let Trial::Works(f) = trial else { return None };
        let channels = if input { f.inputs } else { f.outputs };
        (f.readable && channels > 0).then(|| AudioDeviceDto {
            id: format!("{PREFIX}{name}"),
            name: format!("{PREFIX}{name}"),
            channels,
            sample_rate: f.sample_rate,
            is_default: false,
            backend: "Asio".to_owned(),
        })
    });
    ready.collect()
}

/// What is wrong with the drivers that are not in the list.
pub fn problems() -> Vec<String> {
    let known = known();
    let all = known.drivers.iter();
    all.filter_map(|(name, trial)| trial.problem(name))
        .collect()
}

/// Try the driver before it is needed: this may take longer than opening may.
pub fn prepare(id: &str) {
    if id.starts_with(PREFIX) {
        known().refresh();
    }
}

/// Borrow the device `id` (with [`PREFIX`]). `Err` when another ASIO device is in use.
pub fn open(id: &str, input: bool) -> Result<(cpal::Device, Lease), String> {
    let mut known = known();
    if known.drivers.is_empty() {
        known.refresh();
    }
    may_load(&known.drivers, id.strip_prefix(PREFIX).unwrap_or(id))?;
    // A device that was just closed may need a moment to let go of its driver.
    for _ in 0..20 {
        let id = id.to_owned();
        let got = run(move |d| {
            if d.open.is_none() {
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
        .unwrap_or_else(|| {
            Err("The ASIO driver does not answer any more; restart the app".to_owned())
        });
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
