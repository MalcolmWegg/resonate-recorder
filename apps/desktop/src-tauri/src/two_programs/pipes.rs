//! The window's ends of the two pipes. Taken away from the standard input and output, so that
//! nothing a library prints gets in between, and not passed on to programs started from here:
//! the recorder would not see that the windows are gone.

use std::fs::File;
use std::io;

#[cfg(unix)]
pub fn take() -> io::Result<(File, File)> {
    use std::os::fd::{AsFd, AsRawFd};
    // Copies made this way are closed in programs started from here.
    let from = io::stdin().as_fd().try_clone_to_owned()?;
    let to = io::stdout().as_fd().try_clone_to_owned()?;
    let nothing = File::open("/dev/null")?;
    // SAFETY: only changes what the numbers 0 and 1 stand for; all four are open.
    let ok = unsafe { libc::dup2(nothing.as_raw_fd(), 0) >= 0 && libc::dup2(2, 1) >= 0 };
    if ok {
        Ok((from.into(), to.into()))
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(windows)]
pub fn take() -> io::Result<(File, File)> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{
        SetHandleInformation, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::System::Console::{
        GetStdHandle, SetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    let one = |which, instead| {
        // SAFETY: plain calls. The handle is this program's own, and from here on only the
        // `File` has it.
        unsafe {
            let pipe = GetStdHandle(which);
            if pipe.is_null() || pipe == INVALID_HANDLE_VALUE {
                return Err(io::Error::from(io::ErrorKind::NotConnected));
            }
            if SetHandleInformation(pipe, HANDLE_FLAG_INHERIT, 0) == 0
                || SetStdHandle(which, instead) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(File::from_raw_handle(pipe))
        }
    };
    // SAFETY: as above.
    let errors = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
    Ok((
        one(STD_INPUT_HANDLE, std::ptr::null_mut())?,
        one(STD_OUTPUT_HANDLE, errors)?,
    ))
}
