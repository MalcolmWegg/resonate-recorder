//! Free space on a drive.

use std::path::Path;

use crate::error::Result;

/// Query `(free_bytes, total_bytes)` for the filesystem containing `path`.
pub fn query_disk_space(path: &Path) -> Result<(u64, u64)> {
    #[cfg(unix)]
    {
        unix_space::query(path)
    }
    #[cfg(windows)]
    {
        windows_space::query(path)
    }
}

#[cfg(unix)]
mod unix_space {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    use crate::error::{Result, StorageError};

    #[repr(C)]
    struct StatVfs {
        f_bsize: u64,
        f_frsize: u64,
        f_blocks: u64,
        f_bfree: u64,
        f_bavail: u64,
        f_files: u64,
        f_ffree: u64,
        f_favail: u64,
        f_fsid: u64,
        f_flag: u64,
        f_namemax: u64,
        _spare: [i32; 6],
    }

    extern "C" {
        fn statvfs(path: *const i8, buf: *mut StatVfs) -> i32;
    }

    pub fn query(path: &Path) -> Result<(u64, u64)> {
        let probe = if path.exists() {
            path
        } else {
            path.parent().unwrap_or_else(|| Path::new("/"))
        };
        let cstr = CString::new(probe.as_os_str().as_bytes())
            .map_err(|e| StorageError::InvalidConfig(e.to_string()))?;
        let mut st: StatVfs = unsafe { std::mem::zeroed() };
        // SAFETY: Valid NUL-terminated path and writable StatVfs buffer.
        let rc = unsafe { statvfs(cstr.as_ptr(), &mut st) };
        if rc != 0 {
            return Err(StorageError::Io(std::io::Error::last_os_error()));
        }
        let unit = if st.f_frsize > 0 {
            st.f_frsize
        } else {
            st.f_bsize
        };
        let free = st.f_bavail.saturating_mul(unit);
        let total = st.f_blocks.saturating_mul(unit);
        Ok((free, total))
    }
}

#[cfg(windows)]
mod windows_space {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use crate::error::{Result, StorageError};

    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }

    pub fn query(path: &Path) -> Result<(u64, u64)> {
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut avail = 0u64;
        let mut total = 0u64;
        let mut free = 0u64;
        // SAFETY: NUL-terminated UTF-16 path and valid output pointers.
        let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) };
        if ok == 0 {
            return Err(StorageError::Io(std::io::Error::last_os_error()));
        }
        Ok((avail, total))
    }
}
