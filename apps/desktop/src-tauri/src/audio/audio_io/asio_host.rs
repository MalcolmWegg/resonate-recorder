//! What this program does when it is started as the process of one ASIO driver: it loads the
//! driver, passes its sound through shared memory, and ends when the recorder lets go of it.
//!
//! The recorder reads what it says on its standard output, one line for each step ([`Said`]),
//! and answers on its standard input with the handles of the shared memory.

use std::io::BufRead;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::SetEvent;

use super::asio_count::OwnCount;
use super::asio_driver::{
    crash_quietly, pass_on_messages, position_in, ASIOBufferInfo, ASIOCallbacks, ASIOTime, Driver,
};
use super::asio_link::{clock, Mapping, Said, Share, SAYS};
use super::asio_plan::Wish;
use super::asio_ring::{DriverEnd, Format};
use super::asio_samples::Sample;

/// What the driver's callback works with. It is made before the driver starts and never freed.
struct Work {
    end: DriverEnd<Mapping>,
    count: OwnCount,
    ins: Vec<Channel>,
    outs: Vec<Channel>,
    frames: usize,
    /// The driver wants to hear when the output is filled.
    tell: bool,
    share: Share,
    trouble: Option<Trouble>,
}

struct Channel {
    halves: [*mut u8; 2],
    form: Sample,
}

/// For tests: `RR_ASIO_HOST_TEST=crash:10` or `hang:10`, so many seconds after the start.
struct Trouble {
    crash: bool,
    at: Instant,
}

static WORK: AtomicPtr<Work> = AtomicPtr::new(std::ptr::null_mut());
/// A second call while one is still running would share its memory.
static BUSY: AtomicBool = AtomicBool::new(false);
/// It says that it fell behind.
static STUMBLED: AtomicBool = AtomicBool::new(false);
static BLOCKS: AtomicU32 = AtomicU32::new(0);
/// Something was changed in the driver's panel.
static CHANGED: AtomicBool = AtomicBool::new(false);

static CALLBACKS: ASIOCallbacks = ASIOCallbacks {
    bufferSwitch: Some(switch),
    sampleRateDidChange: Some(rate_changed),
    asioMessage: Some(message),
    bufferSwitchTimeInfo: Some(switch_with_time),
};

unsafe extern "C" fn switch(half: i32, _: i32) {
    handle(half, Driver::position());
}

unsafe fn handle(half: i32, position: Option<i64>) {
    if BUSY.swap(true, Ordering::Acquire) {
        return;
    }
    if let Some(work) = WORK.load(Ordering::Acquire).as_mut() {
        work.block(usize::from(half != 0), position);
    }
    BUSY.store(false, Ordering::Release);
}

unsafe extern "C" fn switch_with_time(time: *mut ASIOTime, half: i32, _: i32) -> *mut ASIOTime {
    handle(half, position_in(time).or_else(Driver::position));
    time
}

unsafe extern "C" fn rate_changed(_: asio_sys::asio_import::ASIOSampleRate) {
    CHANGED.store(true, Ordering::Relaxed);
}

/// The driver asks what we can do, or tells us something. Numbers as in the ASIO SDK.
unsafe extern "C" fn message(what: i32, value: i32, _: *mut std::ffi::c_void, _: *mut f64) -> i32 {
    match what {
        // Is `value` understood?
        1 => i32::from(matches!(value, 2 | 3 | 5 | 6 | 7 | 15)),
        // ASIO 2.
        2 => 2,
        // It wants to be started again. Whether there is a reason is looked up outside of here.
        3 => {
            CHANGED.store(true, Ordering::Relaxed);
            1
        }
        // Out of step; too late.
        5 | 15 => {
            STUMBLED.store(true, Ordering::Relaxed);
            1
        }
        // Its delay has changed; blocks may come with their time.
        6 | 7 => 1,
        _ => 0,
    }
}

impl Work {
    /// # Safety
    /// Only from the driver's callback, for the half of its buffers that is ours now.
    unsafe fn block(&mut self, half: usize, position: Option<i64>) {
        let now = clock();
        self.end.lost(self.count.lost_before(position, now));
        if STUMBLED.swap(false, Ordering::Relaxed) {
            self.end.stumbled();
        }
        if let Some(t) = self.trouble.as_ref().filter(|t| Instant::now() >= t.at) {
            if t.crash {
                std::ptr::null_mut::<u32>().write_volatile(1);
            }
            std::thread::sleep(Duration::from_secs(3_600));
        }
        let (frames, ins, outs) = (self.frames, &self.ins, &self.outs);
        self.end.block(
            now,
            |sound| {
                for (c, ch) in outs.iter().enumerate() {
                    let size = ch.form.bytes();
                    let to = std::slice::from_raw_parts_mut(ch.halves[half], frames * size);
                    for (f, to) in to.chunks_exact_mut(size).enumerate() {
                        let s = sound.and_then(|s| s.get(f * outs.len() + c));
                        ch.form.write(
                            s.map_or(0.0, |s| f32::from_bits(s.load(Ordering::Relaxed))),
                            to,
                        );
                    }
                }
            },
            |to| {
                for (c, ch) in ins.iter().enumerate() {
                    let size = ch.form.bytes();
                    let from = std::slice::from_raw_parts(ch.halves[half], frames * size);
                    let to = to.iter().skip(c).step_by(ins.len());
                    for (to, from) in to.zip(from.chunks_exact(size)) {
                        to.store(ch.form.read(from).to_bits(), Ordering::Relaxed);
                    }
                }
            },
        );
        if self.tell {
            Driver::output_ready();
        }
        BLOCKS.fetch_add(1, Ordering::Relaxed);
        SetEvent(self.share.event as _);
    }
}

fn say(what: &Said) {
    println!("{SAYS}{}", serde_json::to_string(what).unwrap_or_default());
}

/// What the recorder writes. The end of it means: stop.
fn listen() -> Receiver<Share> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(share) = serde_json::from_str(&line) {
                let _ = tx.send(share);
            }
        }
    });
    rx
}

/// Runs until the recorder lets go. The driver is unloaded properly; if that takes too long,
/// the recorder ends this process.
pub fn run(wish: &str) {
    crash_quietly();
    rr_diagnostics::keep_this_process_fast();
    crate::system::hold_memory::hold_for_a_driver();
    let done = serde_json::from_str::<Wish>(wish)
        .map_err(|e| e.to_string())
        .and_then(|wish| work(&wish));
    if let Err(why) = done {
        say(&Said::Refused(why));
    }
}

fn work(wish: &Wish) -> Result<(), String> {
    let from_recorder = listen();
    let driver = Driver::load(&wish.name)?;
    if let Some(rate) = wish.rate {
        if driver.rate() != Ok(rate) {
            driver.try_rate(rate);
        }
    }
    let (ins, outs) = driver.channels()?;
    let ins = if wish.input { ins } else { 0 };
    let outs = if wish.output { outs } else { 0 };
    let count = |n: i32| u16::try_from(n).map_err(|_| "it gives no number of channels".to_owned());
    let fmt = Format {
        ins: count(ins)?,
        outs: count(outs)?,
        rate: driver.rate()?,
        block: driver.block()?,
    };
    if !fmt.is_sane() {
        return Err(format!("it gives impossible settings: {fmt:?}"));
    }
    let mut buffers: Vec<ASIOBufferInfo> = (0..ins)
        .map(|c| (c, 1))
        .chain((0..outs).map(|c| (c, 0)))
        .map(|(channel, input)| ASIOBufferInfo {
            isInput: input,
            channelNum: channel,
            buffers: [std::ptr::null_mut(); 2],
        })
        .collect();
    // SAFETY: the callbacks are static.
    unsafe { driver.create_buffers(&mut buffers, fmt.block, &CALLBACKS)? };
    let mut channels = Vec::new();
    for b in &buffers {
        let halves = b.buffers;
        channels.push(Channel {
            halves: halves.map(|p| p.cast()),
            // Some only know the form once there are buffers.
            form: driver.sample(b.channelNum, b.isInput != 0)?,
        });
    }
    let outs = channels.split_off(usize::from(fmt.ins));
    say(&Said::Ready(fmt));

    let share = loop {
        pass_on_messages();
        match from_recorder.recv_timeout(Duration::from_millis(10)) {
            Ok(share) => break share,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                driver.unload();
                return Ok(());
            }
        }
    };
    let mem = Mapping::from_recorder(share, fmt.words())?;
    let work = Box::new(Work {
        end: DriverEnd::new(mem, fmt).ok_or("the shared memory is too small")?,
        count: OwnCount::new(fmt.block, fmt.rate),
        ins: channels,
        outs,
        frames: fmt.block as usize,
        tell: Driver::output_ready(),
        share,
        trouble: trouble(),
    });
    WORK.store(Box::into_raw(work), Ordering::Release);
    driver.start()?;
    // The recorder counts on sound when it hears that the driver runs. An interface without a
    // clock may never deliver any; that is shown in the app.
    let started = Instant::now();
    while BLOCKS.load(Ordering::Relaxed) == 0 && started.elapsed() < Duration::from_secs(3) {
        pass_on_messages();
        std::thread::sleep(Duration::from_millis(2));
    }
    say(&Said::Runs);
    while !matches!(from_recorder.try_recv(), Err(TryRecvError::Disconnected)) {
        pass_on_messages();
        std::thread::sleep(Duration::from_millis(20));
        if CHANGED.swap(false, Ordering::Relaxed) {
            // Some drivers ask to be started again for no reason, in the middle of a take.
            let now = (driver.rate(), driver.block());
            if now != (Ok(fmt.rate), Ok(fmt.block)) {
                return Err("its settings were changed".to_owned());
            }
        }
    }
    driver.unload();
    say(&Said::Stopped);
    Ok(())
}

fn trouble() -> Option<Trouble> {
    let wanted = std::env::var("RR_ASIO_HOST_TEST").ok()?;
    let (what, secs) = wanted.split_once(':')?;
    Some(Trouble {
        crash: what == "crash",
        at: Instant::now() + Duration::from_secs(secs.parse().ok()?),
    })
}
