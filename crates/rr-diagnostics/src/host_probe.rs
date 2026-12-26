//! Real host measurements for the Pre-Flight check. Anything that cannot be measured on the
//! current OS is left as `None` (reported as "not measured"), never assumed healthy.
//!
//! - Linux: CPU governor, `usbcore.autosuspend`, `pcie_aspm` policy, Wi-Fi/Bluetooth state from
//!   sysfs, record-path filesystem types from `/proc/self/mounts`.
//! - Windows: active power scheme, USB selective suspend and PCIe ASPM via `powercfg` (GUIDs
//!   and hex indices only — locale independent), filesystem via `GetVolumeInformationW`.

use std::path::{Path, PathBuf};

/// Measured host properties (`None` = not measurable here).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostProbe {
    pub high_performance_power_plan: Option<bool>,
    pub usb_selective_suspend_enabled: Option<bool>,
    pub pcie_aspm_enabled: Option<bool>,
    pub defender_excluded_paths: Option<bool>,
    pub wifi_or_bt_active: Option<bool>,
    pub filesystem_types: Vec<(PathBuf, String)>,
}

/// Probe the host for the given record destinations.
pub fn probe_host(record_paths: &[PathBuf]) -> HostProbe {
    #[cfg(target_os = "linux")]
    {
        linux::probe(record_paths)
    }
    #[cfg(windows)]
    {
        windows::probe(record_paths)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = record_paths;
        HostProbe::default()
    }
}

/// Normalise OS filesystem names for the FAT32 check.
pub fn normalize_fs_name(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "vfat" | "fat32" | "msdos" | "fat" => "FAT32".into(),
        "exfat" => "exFAT".into(),
        "ntfs" | "ntfs3" | "fuseblk" => "NTFS".into(),
        other => other.into(),
    }
}

/// Longest mount point in `mounts` (`/proc/self/mounts` format) containing `path`.
pub fn fs_type_for_path(mounts: &str, path: &Path) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for line in mounts.lines() {
        let mut f = line.split_whitespace();
        let (_, Some(mnt), Some(fstype)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let mnt = mnt.replace("\\040", " ");
        if path.starts_with(&mnt) && best.as_ref().is_none_or(|(len, _)| mnt.len() > *len) {
            best = Some((mnt.len(), fstype.to_owned()));
        }
    }
    best.map(|(_, fs)| normalize_fs_name(&fs))
}

/// Nearest existing ancestor (a record folder may not exist yet).
fn existing_ancestor(path: &Path) -> Option<PathBuf> {
    let mut p = Some(path);
    while let Some(cur) = p {
        if let Ok(c) = cur.canonicalize() {
            return Some(c);
        }
        p = cur.parent();
    }
    None
}

#[cfg(target_os = "linux")]
mod linux {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::{existing_ancestor, fs_type_for_path, HostProbe};

    fn read(p: impl AsRef<Path>) -> Option<String> {
        fs::read_to_string(p).ok().map(|s| s.trim().to_owned())
    }

    fn governors() -> Option<bool> {
        let mut seen = false;
        let mut all_perf = true;
        for e in fs::read_dir("/sys/devices/system/cpu").ok()?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.starts_with("cpu") || !name[3..].chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if let Some(g) = read(e.path().join("cpufreq/scaling_governor")) {
                seen = true;
                all_perf &= g == "performance";
            }
        }
        seen.then_some(all_perf)
    }

    fn usb_autosuspend() -> Option<bool> {
        let v: i64 = read("/sys/module/usbcore/parameters/autosuspend")?
            .parse()
            .ok()?;
        Some(v >= 0)
    }

    fn aspm() -> Option<bool> {
        let policy = read("/sys/module/pcie_aspm/parameters/policy")?;
        let selected = policy
            .split_whitespace()
            .find(|w| w.starts_with('['))?
            .trim_matches(|c| c == '[' || c == ']')
            .to_owned();
        Some(selected != "performance")
    }

    fn wireless_active() -> Option<bool> {
        let mut wifi = false;
        if let Ok(rd) = fs::read_dir("/sys/class/net") {
            for e in rd.flatten() {
                let p = e.path();
                if p.join("wireless").exists() && read(p.join("operstate")).as_deref() == Some("up")
                {
                    wifi = true;
                }
            }
        }
        let mut bt = false;
        if let Ok(rd) = fs::read_dir("/sys/class/rfkill") {
            for e in rd.flatten() {
                let p = e.path();
                if read(p.join("type")).as_deref() == Some("bluetooth")
                    && read(p.join("soft")).as_deref() == Some("0")
                    && read(p.join("hard")).as_deref() == Some("0")
                {
                    bt = true;
                }
            }
        }
        Some(wifi || bt)
    }

    pub fn probe(record_paths: &[PathBuf]) -> HostProbe {
        let mounts = read("/proc/self/mounts").unwrap_or_default();
        let filesystem_types = record_paths
            .iter()
            .filter_map(|p| {
                let real = existing_ancestor(p)?;
                fs_type_for_path(&mounts, &real).map(|fs| (p.clone(), fs))
            })
            .collect();
        HostProbe {
            high_performance_power_plan: governors(),
            usb_selective_suspend_enabled: usb_autosuspend(),
            pcie_aspm_enabled: aspm(),
            // No Windows Defender on Linux; AV exclusions are not measurable generically.
            defender_excluded_paths: None,
            wifi_or_bt_active: wireless_active(),
            filesystem_types,
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::{existing_ancestor, normalize_fs_name, HostProbe};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const HIGH_PERFORMANCE: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
    const ULTIMATE_PERFORMANCE: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";

    #[link(name = "kernel32")]
    extern "system" {
        fn GetVolumePathNameW(file: *const u16, out: *mut u16, len: u32) -> i32;
        fn GetVolumeInformationW(
            root: *const u16,
            name: *mut u16,
            name_len: u32,
            serial: *mut u32,
            max_comp: *mut u32,
            flags: *mut u32,
            fs_name: *mut u16,
            fs_name_len: u32,
        ) -> i32;
    }

    fn powercfg(args: &[&str]) -> Option<String> {
        let out = Command::new("powercfg")
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).to_ascii_lowercase())
    }

    /// First `0x........` value in `powercfg /query` output = current AC index.
    fn ac_index(text: &str) -> Option<u32> {
        text.split_whitespace()
            .find(|w| w.starts_with("0x") && w.len() == 10)
            .and_then(|w| u32::from_str_radix(&w[2..], 16).ok())
    }

    fn query(sub: &str, setting: &str) -> Option<u32> {
        ac_index(&powercfg(&["/query", "SCHEME_CURRENT", sub, setting])?)
    }

    fn fs_name(path: &Path) -> Option<String> {
        let real = existing_ancestor(path)?;
        let wide: Vec<u16> = real.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut root = vec![0u16; 1024];
        let mut fs = vec![0u16; 64];
        // SAFETY: buffers are valid for the lengths passed; strings are NUL-terminated.
        let ok = unsafe {
            GetVolumePathNameW(wide.as_ptr(), root.as_mut_ptr(), root.len() as u32) != 0
                && GetVolumeInformationW(
                    root.as_ptr(),
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    fs.as_mut_ptr(),
                    fs.len() as u32,
                ) != 0
        };
        if !ok {
            return None;
        }
        let end = fs.iter().position(|&c| c == 0).unwrap_or(fs.len());
        Some(normalize_fs_name(&String::from_utf16_lossy(&fs[..end])))
    }

    pub fn probe(record_paths: &[PathBuf]) -> HostProbe {
        let scheme = powercfg(&["/getactivescheme"]);
        HostProbe {
            high_performance_power_plan: scheme
                .map(|s| s.contains(HIGH_PERFORMANCE) || s.contains(ULTIMATE_PERFORMANCE)),
            usb_selective_suspend_enabled: query(
                "2a737441-1930-4402-8d77-b2bebba308a3",
                "48e6b7a6-50f5-4782-a5d4-53bb8f07e226",
            )
            .map(|v| v != 0),
            pcie_aspm_enabled: query(
                "501a4d13-42af-4429-9fd1-a8218c268e20",
                "ee12f906-d277-404b-b6da-e5fa1a576df5",
            )
            .map(|v| v != 0),
            // Reading Defender exclusions requires elevation; never guessed.
            defender_excluded_paths: None,
            wifi_or_bt_active: None,
            filesystem_types: record_paths
                .iter()
                .filter_map(|p| fs_name(p).map(|fs| (p.clone(), fs)))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_record_paths_to_their_mount_filesystem() {
        let mounts = "/dev/sda1 / ext4 rw 0 0\n/dev/sdb1 /media/cart/SD\\040CARD vfat rw 0 0\n";
        assert_eq!(
            fs_type_for_path(mounts, Path::new("/media/cart/SD CARD/S001")).as_deref(),
            Some("FAT32")
        );
        assert_eq!(
            fs_type_for_path(mounts, Path::new("/home/dev/rec")).as_deref(),
            Some("ext4")
        );
    }
}
