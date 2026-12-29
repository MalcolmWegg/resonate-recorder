//! Starts the helper as administrator. Windows asks the operator first.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_CANCELLED, HANDLE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows_sys::Win32::System::Threading::WaitForSingleObject;
use windows_sys::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
    SHELLEXECUTEINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

use super::exchange::Order;
use super::Helper;

/// Null if Windows did not hand one out.
pub struct Elevated(HANDLE);

impl Helper for Elevated {
    fn has_ended(&self) -> Option<bool> {
        if self.0.is_null() {
            return None;
        }
        // SAFETY: the handle is ours until `drop`.
        Some(unsafe { WaitForSingleObject(self.0, 0) } == WAIT_OBJECT_0)
    }
}

impl Drop for Elevated {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: ours, and closed once.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// Comes back when the operator has answered. `owner` = window handle, so that the question
/// comes to the front.
pub fn start_helper(order: &Order) -> Result<Elevated, String> {
    let exe = std::env::current_exe().map_err(|e| format!("this program was not found: {e}"))?;
    let wide = |s: &OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, exe, args) = (
        wide(OsStr::new("runas")),
        wide(exe.as_os_str()),
        wide(&order.write()),
    );
    // SAFETY: plain numbers and pointers, for which zero is valid.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
    info.hwnd = crate::system::screen::owner() as _;
    info.lpVerb = verb.as_ptr();
    info.lpFile = exe.as_ptr();
    info.lpParameters = args.as_ptr();
    info.nShow = SW_HIDE;
    // SAFETY: the texts end in a zero and outlive the call; `info` is filled in as documented.
    // COM is closed on the thread that opened it, and only if it was.
    let failed = unsafe {
        let mode = (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32;
        let com = CoInitializeEx(std::ptr::null(), mode) >= 0;
        let failed = (ShellExecuteExW(&mut info) == 0).then(|| GetLastError());
        if com {
            CoUninitialize();
        }
        failed
    };
    match failed {
        None => Ok(Elevated(info.hProcess)),
        Some(ERROR_CANCELLED) => {
            Err("Windows was not given permission. Nothing was measured".to_owned())
        }
        Some(code) => Err(format!(
            "Windows did not start the measurement (code {code})"
        )),
    }
}
