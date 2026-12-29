use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{Volume, BUILT_IN, IN_USE};

/// Mount point, device and file system.
type Mount = (PathBuf, String, String);

fn mounts() -> Vec<Mount> {
    let table = fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let line = |l: &str| {
        let mut words = l.split(' ');
        let device = unescape(words.next()?);
        let at = PathBuf::from(unescape(words.next()?));
        Some((at, device, words.next()?.to_owned()))
    };
    table.lines().filter_map(line).collect()
}

/// The drive `folder` is on.
fn mount(folder: &Path) -> Option<Mount> {
    let folder = folder.canonicalize().ok()?;
    mounts()
        .into_iter()
        .filter(|(at, ..)| folder.starts_with(at))
        // The last of two on the same place lies on top.
        .max_by_key(|(at, ..)| at.components().count())
}

/// The kernel writes a space in a name as `\040`.
fn unescape(word: &str) -> String {
    let codes = [
        ("\\040", " "),
        ("\\011", "\t"),
        ("\\012", "\n"),
        ("\\134", "\\"),
    ];
    codes
        .iter()
        .fold(word.to_owned(), |w, (code, c)| w.replace(code, c))
}

pub fn mount_of(folder: &Path) -> Option<PathBuf> {
    mount(folder).map(|(at, ..)| at)
}

/// The name under `/dev/disk/WHAT` that stands for `device`.
fn name_in(what: &str, device: &Path) -> Option<String> {
    let names = fs::read_dir(Path::new("/dev/disk").join(what)).ok()?;
    let mut names = names.flatten().map(|n| n.path());
    let name = names.find(|n| n.canonicalize().is_ok_and(|to| to == device))?;
    Some(name.file_name()?.to_string_lossy().replace("\\x20", " "))
}

fn volume((at, device, file_system): Mount) -> Option<Volume> {
    let device = Path::new(&device)
        .is_absolute()
        .then(|| fs::canonicalize(&device).ok())??;
    Some(Volume {
        id: name_in("by-uuid", &device)?,
        label: name_in("by-label", &device).unwrap_or_default(),
        file_system,
        at,
    })
}

pub fn volume_of(folder: &Path) -> Option<Volume> {
    volume(mount(folder)?)
}

pub fn mounted() -> Vec<Volume> {
    mounts().into_iter().filter_map(volume).collect()
}

pub fn can_eject(folder: &Path) -> Result<(), String> {
    let (at, device, _) = mount(folder).ok_or("the drive does not answer")?;
    let name = Path::new(&device).file_name().unwrap_or_default();
    let sys = fs::canonicalize(Path::new("/sys/class/block").join(name));
    let sys = sys.map_err(|_| BUILT_IN)?;
    // The partition lies in the folder of its disk.
    let removable = sys
        .ancestors()
        .take(2)
        .any(|d| fs::read_to_string(d.join("removable")).is_ok_and(|r| r.trim() == "1"));
    let outside = sys.components().any(|c| {
        let c = c.as_os_str().to_string_lossy();
        c.starts_with("usb") || c.starts_with("mmc")
    });
    if at == Path::new("/") || !(removable || outside) {
        return Err(BUILT_IN.into());
    }
    Ok(())
}

pub fn eject(folder: &Path) -> Result<(), String> {
    let (_, device, _) = mount(folder).ok_or("the drive does not answer")?;
    let udisks = |what: &str| {
        Command::new("udisksctl")
            .args([what, "--no-user-interaction", "-b", &device])
            .env("LC_ALL", "C")
            .output()
            .map_err(|e| format!("udisksctl cannot be run: {e}"))
    };
    let out = udisks("unmount")?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(if why.contains("busy") {
            IN_USE.into()
        } else {
            why.trim().to_owned()
        });
    }
    // Everything is on the drive now. That its light goes out as well is a courtesy.
    let _ = udisks("power-off");
    Ok(())
}

/// By udisks, as the file manager does it: the app has no rights over disks of its own.
pub fn format_card(at: &Path, name: &str) -> Result<(), String> {
    let (_, device, _) = mount(at).ok_or("the card does not answer")?;
    let device = fs::canonicalize(&device).map_err(|e| e.to_string())?;
    let block = device.file_name().unwrap_or_default().to_string_lossy();
    let run = |program: &str, args: &[&str]| {
        let out = Command::new(program).args(args).env("LC_ALL", "C").output();
        let out = out.map_err(|e| format!("{program} cannot be run: {e}"))?;
        let why = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        (out.status.success()).then_some(()).ok_or(why)
    };
    let path = device.to_string_lossy();
    let disk = |what| run("udisksctl", &[what, "--no-user-interaction", "-b", &path]);
    disk("unmount").map_err(|why| {
        if why.contains("busy") {
            IN_USE.to_owned()
        } else {
            why
        }
    })?;
    let object = format!("/org/freedesktop/UDisks2/block_devices/{block}");
    let formatted = run(
        "busctl",
        &[
            "--timeout=600",
            "call",
            "org.freedesktop.UDisks2",
            &object,
            "org.freedesktop.UDisks2.Block",
            "Format",
            "sa{sv}",
            "exfat",
            "1",
            "label",
            "s",
            name,
        ],
    );
    let back = disk("mount");
    formatted.and(back)
}
