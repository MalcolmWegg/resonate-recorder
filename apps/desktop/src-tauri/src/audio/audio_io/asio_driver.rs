//! One loaded ASIO driver, spoken to through Steinberg's own functions. Only ever used in a
//! process of its own (`asio_host`, and the trial in `asio`): a driver runs inside the program
//! that loads it and takes it down when it crashes.

use std::ffi::{c_char, c_void, CStr, CString};

use asio_sys::asio_import as sdk;
use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::Diagnostics::Debug as dbg;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
};

use super::asio_samples::Sample;
use super::driver_trial::Found;

pub use sdk::{ASIOBufferInfo, ASIOCallbacks, ASIOTime};

/// Exit code after a crash that this program caught.
const CRASHED: u32 = 0xC000_0005;

unsafe extern "system" fn gone(_: *const dbg::EXCEPTION_POINTERS) -> i32 {
    TerminateProcess(GetCurrentProcess(), CRASHED);
    0
}

/// End at once when a driver crashes: no window that waits for a click, no report that takes
/// seconds. The recorder is waiting to start again.
pub fn crash_quietly() {
    // SAFETY: both only change how this process itself ends.
    unsafe {
        dbg::SetErrorMode(dbg::SEM_FAILCRITICALERRORS | dbg::SEM_NOGPFAULTERRORBOX);
        dbg::SetUnhandledExceptionFilter(Some(gone));
    }
}

/// Some drivers have a window of their own and stand still if nobody passes on its messages.
pub fn pass_on_messages() {
    // SAFETY: plain message loop on the thread that loaded the driver.
    unsafe {
        let mut m: MSG = std::mem::zeroed();
        while PeekMessageW(&mut m, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

fn fine(code: i32) -> Result<(), String> {
    Err(match code {
        0 | 0x3f48_47a0 => return Ok(()),
        -1000 => "it is not connected, or another program uses it".to_owned(),
        -999 => "the interface reports a fault".to_owned(),
        -997 => "it cannot run with these settings".to_owned(),
        -996 => "its clock is not running".to_owned(),
        -995 => "it has no such sample rate or no clock".to_owned(),
        -994 => "it is out of memory".to_owned(),
        other => format!("the driver says error {other}"),
    })
}

/// The driver this process has loaded. It may only be used by the thread that loaded it.
pub struct Driver {
    _only_here: std::marker::PhantomData<*mut ()>,
}

impl Driver {
    pub fn load(name: &str) -> Result<Self, String> {
        let name = CString::new(name).map_err(|_| "its name is not valid".to_owned())?;
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: `name` and `info` live through the calls. The window is this process's own;
        // drivers may use it as the owner of theirs.
        unsafe {
            CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
            let none = std::ptr::null_mut();
            let nothing: *const u16 = std::ptr::null();
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                nothing,
                0,
                0,
                0,
                0,
                0,
                none,
                none,
                none,
                nothing.cast(),
            );
            if !sdk::load_asio_driver(name.as_ptr().cast_mut()) {
                return Err("Windows cannot load it".to_owned());
            }
            let mut info: sdk::ASIODriverInfo = std::mem::zeroed();
            info.asioVersion = 2;
            info.sysRef = window.cast::<c_void>();
            let code = sdk::ASIOInit(&mut info);
            fine(code).map_err(|why| {
                let said: [c_char; 124] = info.errorMessage;
                let end = said.iter().position(|c| *c == 0);
                let said = end.map(|_| CStr::from_ptr(said.as_ptr()).to_string_lossy());
                match said.as_deref().map(str::trim) {
                    Some(s) if !s.is_empty() => format!("{why} ({s})"),
                    _ => why,
                }
            })?;
        }
        Ok(Self {
            _only_here: std::marker::PhantomData,
        })
    }

    pub fn channels(&self) -> Result<(i32, i32), String> {
        let (mut ins, mut outs) = (0, 0);
        // SAFETY: a driver is loaded; both numbers are written before they are read.
        fine(unsafe { sdk::ASIOGetChannels(&mut ins, &mut outs) })?;
        Ok((ins, outs))
    }

    pub fn rate(&self) -> Result<u32, String> {
        let mut rate = 0.0;
        // SAFETY: as above.
        fine(unsafe { sdk::get_sample_rate(&mut rate) })?;
        Ok(rate.round() as u32)
    }

    /// Change the rate if the driver has it. What it runs at afterwards is in [`Self::rate`].
    pub fn try_rate(&self, rate: u32) {
        let rate = f64::from(rate);
        // SAFETY: a driver is loaded.
        unsafe {
            if fine(sdk::can_sample_rate(rate)).is_ok() {
                sdk::set_sample_rate(rate);
            }
        }
    }

    /// The buffer size set in the driver's own panel.
    pub fn block(&self) -> Result<u32, String> {
        let (mut min, mut max, mut preferred, mut step) = (0, 0, 0, 0);
        // SAFETY: as above.
        fine(unsafe { sdk::ASIOGetBufferSize(&mut min, &mut max, &mut preferred, &mut step) })?;
        u32::try_from(preferred)
            .ok()
            .filter(|b| *b > 0)
            .ok_or_else(|| format!("it gives an impossible buffer size: {preferred}"))
    }

    pub fn sample(&self, channel: i32, input: bool) -> Result<Sample, String> {
        // SAFETY: all fields are plain numbers.
        let mut info: sdk::ASIOChannelInfo = unsafe { std::mem::zeroed() };
        (info.channel, info.isInput) = (channel, i32::from(input));
        // SAFETY: `info` lives through the call.
        fine(unsafe { sdk::ASIOGetChannelInfo(&mut info) })?;
        Sample::from_asio(info.type_)
            .ok_or_else(|| format!("its sample format ({}) is not supported", info.type_))
    }

    /// Inputs and outputs together: every further call would take away the buffers before.
    ///
    /// # Safety
    /// `callbacks` must live until the driver is gone.
    pub unsafe fn create_buffers(
        &self,
        buffers: &mut [ASIOBufferInfo],
        block: u32,
        callbacks: &'static ASIOCallbacks,
    ) -> Result<(), String> {
        fine(sdk::ASIOCreateBuffers(
            buffers.as_mut_ptr(),
            buffers.len() as i32,
            block as i32,
            std::ptr::from_ref(callbacks).cast_mut(),
        ))?;
        let empty = |b: &ASIOBufferInfo| {
            let both = b.buffers;
            both.iter().any(|p| p.is_null())
        };
        if buffers.iter().any(empty) {
            return Err("it gives no buffers".to_owned());
        }
        Ok(())
    }

    pub fn start(&self) -> Result<(), String> {
        // SAFETY: a driver is loaded.
        fine(unsafe { sdk::ASIOStart() })
    }

    /// Tell the driver that the output is filled. True if it wants to be told.
    pub fn output_ready() -> bool {
        // SAFETY: allowed at any time, also inside a callback.
        unsafe { sdk::ASIOOutputReady() == 0 }
    }

    /// Samples since the start, as the driver counts them.
    pub fn position() -> Option<i64> {
        let mut at = sdk::ASIOSamples { hi: 0, lo: 0 };
        let mut time = sdk::ASIOTimeStamp { hi: 0, lo: 0 };
        // SAFETY: allowed inside a callback; both live through the call.
        let known = unsafe { sdk::ASIOGetSamplePosition(&mut at, &mut time) } == 0;
        known.then(|| whole(at.hi, at.lo))
    }

    pub fn unload(self) {
        // SAFETY: in the order of Steinberg's own example. Stopping twice does no harm.
        unsafe {
            sdk::ASIOStop();
            sdk::ASIODisposeBuffers();
            sdk::ASIOExit();
            sdk::remove_current_driver();
        }
    }
}

fn whole(hi: u32, lo: u32) -> i64 {
    (u64::from(hi) << 32 | u64::from(lo)) as i64
}

/// The count that came with a block.
///
/// # Safety
/// `time` is null or what the driver has just passed on.
pub unsafe fn position_in(time: *const ASIOTime) -> Option<i64> {
    const POSITION_IS_VALID: u32 = 2;
    let info = time.as_ref()?.timeInfo;
    let (flags, at) = (info.flags, info.samplePosition);
    (flags & POSITION_IS_VALID != 0).then(|| whole(at.hi, at.lo))
}

/// Everything the device list needs to know about the driver `name`.
pub fn look_at(name: &str) -> Option<Found> {
    let d = Driver::load(name).ok()?;
    let look = || {
        let (ins, outs) = d.channels().ok()?;
        let readable = |n: i32, input| (0..n).all(|c| d.sample(c, input).is_ok());
        Some(Found {
            inputs: u16::try_from(ins).unwrap_or(0),
            outputs: u16::try_from(outs).unwrap_or(0),
            sample_rate: d.rate().ok()?,
            readable: readable(ins, true) && readable(outs, false),
        })
    };
    let found = look();
    d.unload();
    found
}
