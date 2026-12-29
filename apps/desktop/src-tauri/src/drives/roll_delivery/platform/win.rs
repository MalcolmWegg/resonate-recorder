use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW,
    CM_Get_Device_Interface_PropertyW, CM_Get_Parent, CM_Locate_DevNodeW, CM_Request_Device_EjectW,
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
};
use windows_sys::Win32::Devices::Properties::DEVPKEY_Device_InstanceId;
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    BusType1394, BusTypeMmc, BusTypeSd, BusTypeUsb, CreateFileW, FlushFileBuffers, GetDriveTypeW,
    GetLogicalDrives, GetVolumeInformationW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Diagnostics::Debug::{SetThreadErrorMode, SEM_FAILCRITICALERRORS};
use windows_sys::Win32::System::Ioctl::{
    PropertyStandardQuery, StorageDeviceProperty, FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME,
    GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_EJECT_MEDIA, IOCTL_STORAGE_GET_DEVICE_NUMBER,
    IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR, STORAGE_DEVICE_NUMBER,
    STORAGE_PROPERTY_QUERY,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use super::{Volume, BUILT_IN, IN_USE};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const TRIES: u32 = 20;
const TRY_AGAIN: Duration = Duration::from_millis(250);

fn wide(text: &Path) -> Vec<u16> {
    text.as_os_str().encode_wide().chain([0]).collect()
}

fn text(wide: &[u16]) -> String {
    let end = wide.iter().position(|c| *c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(wide.get(..end).unwrap_or_default())
}

struct Device(HANDLE);

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: opened by `open` below, closed once.
        unsafe { CloseHandle(self.0) };
    }
}

impl Device {
    fn open(name: &[u16], access: u32) -> Option<Self> {
        // SAFETY: `name` ends with a zero, no other pointer is given.
        let h = unsafe {
            CreateFileW(
                name.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        (h != INVALID_HANDLE_VALUE).then_some(Self(h))
    }

    /// `None` = refused.
    fn ask<I, O>(&self, code: u32, input: Option<&I>, output: Option<&mut O>) -> Option<()> {
        let mut n = 0;
        let (i, i_len) = input.map_or((null(), 0), |i| {
            (std::ptr::from_ref(i).cast::<c_void>(), size_of::<I>())
        });
        let (o, o_len) = output.map_or((null_mut(), 0), |o| {
            (std::ptr::from_mut(o).cast::<c_void>(), size_of::<O>())
        });
        // SAFETY: both buffers live through the call and are as long as said.
        let ok = unsafe {
            DeviceIoControl(
                self.0,
                code,
                i,
                i_len as u32,
                o,
                o_len as u32,
                &mut n,
                null_mut(),
            )
        };
        (ok != 0).then_some(())
    }

    fn tell(&self, code: u32) -> Option<()> {
        self.ask::<(), ()>(code, None, None)
    }

    fn disk_number(&self) -> Option<u32> {
        // SAFETY: plain numbers, zero is a value.
        let mut n: STORAGE_DEVICE_NUMBER = unsafe { std::mem::zeroed() };
        self.ask::<(), _>(IOCTL_STORAGE_GET_DEVICE_NUMBER, None, Some(&mut n))?;
        Some(n.DeviceNumber)
    }

    /// Can the disk behind this be unplugged?
    fn is_outside(&self) -> bool {
        // SAFETY: plain numbers, zero is a value.
        let (mut query, mut found): (STORAGE_PROPERTY_QUERY, STORAGE_DEVICE_DESCRIPTOR) =
            unsafe { std::mem::zeroed() };
        query.PropertyId = StorageDeviceProperty;
        query.QueryType = PropertyStandardQuery;
        self.ask(IOCTL_STORAGE_QUERY_PROPERTY, Some(&query), Some(&mut found))
            .is_some()
            && [BusTypeUsb, BusTypeSd, BusTypeMmc, BusType1394].contains(&found.BusType)
    }
}

/// `C:\`, or the folder a drive hangs in.
pub fn mount_of(folder: &Path) -> Option<PathBuf> {
    if folder.as_os_str().is_empty() {
        return None;
    }
    let mut at = vec![0u16; 1024];
    // SAFETY: the buffer is as long as said.
    let ok = unsafe { GetVolumePathNameW(wide(folder).as_ptr(), at.as_mut_ptr(), at.len() as u32) };
    (ok != 0).then(|| PathBuf::from(text(&at)))
}

/// The volume behind the mount, as a device name without the last `\`.
fn volume(at: &Path) -> Option<Vec<u16>> {
    let mut name = [0u16; 64];
    // SAFETY: the buffer is as long as said.
    let ok = unsafe {
        GetVolumeNameForVolumeMountPointW(wide(at).as_ptr(), name.as_mut_ptr(), name.len() as u32)
    };
    let name = (ok != 0).then(|| text(&name))?;
    Some(wide(Path::new(name.trim_end_matches('\\'))))
}

/// The serial number in the file system. The volume name of Windows would not do: for a card
/// reader it belongs to the slot, so every card in it has the same.
fn volume_at(at: PathBuf) -> Option<Volume> {
    let (mut label, mut serial, mut before) = ([0u16; 64], 0, 0);
    let mut file_system = [0u16; 32];
    // SAFETY: the buffers are as long as said, what is not wanted is null.
    let ok = unsafe {
        // An empty card reader must not open a window that asks for a card.
        SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut before);
        let ok = GetVolumeInformationW(
            wide(&at).as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            &mut serial,
            null_mut(),
            null_mut(),
            file_system.as_mut_ptr(),
            file_system.len() as u32,
        );
        SetThreadErrorMode(before, null_mut());
        ok
    };
    (ok != 0).then(|| Volume {
        id: format!("{serial:08X}"),
        label: text(&label),
        file_system: text(&file_system),
        at,
    })
}

pub fn volume_of(folder: &Path) -> Option<Volume> {
    volume_at(mount_of(folder)?)
}

/// All drives on this computer with a letter. Network drives may take long and are left out.
pub fn mounted() -> Vec<Volume> {
    // SAFETY: gives a number, one bit for each letter.
    let letters = unsafe { GetLogicalDrives() };
    (b'A'..=b'Z')
        .enumerate()
        .filter(|(i, _)| letters & (1 << i) != 0)
        .map(|(_, letter)| PathBuf::from(format!("{}:\\", char::from(letter))))
        .filter(|at| [DRIVE_REMOVABLE, DRIVE_FIXED].contains(&kind(at)))
        .filter_map(volume_at)
        .collect()
}

fn kind(at: &Path) -> u32 {
    // SAFETY: the name ends with a zero.
    unsafe { GetDriveTypeW(wide(at).as_ptr()) }
}

pub fn can_eject(folder: &Path) -> Result<(), String> {
    let at = mount_of(folder).ok_or("the drive does not answer")?;
    match kind(&at) {
        DRIVE_REMOVABLE => Ok(()),
        DRIVE_FIXED => {
            let device = volume(&at).and_then(|v| Device::open(&v, 0));
            let outside = device.is_some_and(|d| d.is_outside());
            outside.then_some(()).ok_or_else(|| BUILT_IN.into())
        }
        _ => Err("only a drive on this computer can be ejected".into()),
    }
}

pub fn eject(folder: &Path) -> Result<(), String> {
    let at = mount_of(folder).ok_or("the drive does not answer")?;
    let name = volume(&at).ok_or("the drive does not answer")?;
    if kind(&at) == DRIVE_REMOVABLE {
        eject_card(&name)
    } else {
        eject_disk(&name)
    }
}

/// A card or stick: lock it, so that no file can be open, and give it back.
fn eject_card(name: &[u16]) -> Result<(), String> {
    let device = Device::open(name, GENERIC_READ | GENERIC_WRITE);
    let device = device.ok_or("Windows does not let the app eject this drive")?;
    // SAFETY: a handle opened for writing.
    unsafe { FlushFileBuffers(device.0) };
    let mut locked = None;
    for _ in 0..TRIES {
        locked = device.tell(FSCTL_LOCK_VOLUME);
        if locked.is_some() {
            break;
        }
        std::thread::sleep(TRY_AGAIN);
    }
    locked.ok_or(IN_USE)?;
    device
        .tell(FSCTL_DISMOUNT_VOLUME)
        .ok_or("Windows did not let go of this drive")?;
    // Everything is on the drive now. Not every reader can push a card out.
    let _ = device.tell(IOCTL_STORAGE_EJECT_MEDIA);
    Ok(())
}

/// A disk on a cable: what "Safely remove hardware" does.
fn eject_disk(name: &[u16]) -> Result<(), String> {
    const NOT_FOUND: &str = "Windows does not name the device of this drive";
    let number = Device::open(name, 0).and_then(|d| d.disk_number());
    let number = number.ok_or(NOT_FOUND)?;
    let disk = disks()
        .into_iter()
        .find(|path| Device::open(path, 0).and_then(|d| d.disk_number()) == Some(number));
    let node = disk.and_then(|path| parent_node(&path)).ok_or(NOT_FOUND)?;
    for _ in 0..TRIES {
        let (mut veto, mut who) = (0, [0u16; 260]);
        // SAFETY: the buffer is as long as said, the node was given by Windows.
        let done = unsafe {
            CM_Request_Device_EjectW(node, &mut veto, who.as_mut_ptr(), who.len() as u32, 0)
        };
        if done == CR_SUCCESS && veto == 0 {
            return Ok(());
        }
        std::thread::sleep(TRY_AGAIN);
    }
    Err(IN_USE.into())
}

/// The device names of all disks, each with its zero.
fn disks() -> Vec<Vec<u16>> {
    let (guid, flags) = (
        &GUID_DEVINTERFACE_DISK,
        CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
    );
    let mut len = 0;
    // SAFETY: only a number is written.
    if unsafe { CM_Get_Device_Interface_List_SizeW(&mut len, guid, null(), flags) } != CR_SUCCESS {
        return Vec::new();
    }
    let mut all = vec![0u16; len as usize];
    // SAFETY: the buffer is as long as said.
    let done = unsafe { CM_Get_Device_Interface_ListW(guid, null(), all.as_mut_ptr(), len, flags) };
    if done != CR_SUCCESS {
        return Vec::new();
    }
    all.split_inclusive(|c| *c == 0)
        .filter(|name| name.len() > 1)
        .map(<[u16]>::to_vec)
        .collect()
}

/// The device the disk hangs on, which is what can be unplugged.
fn parent_node(disk: &[u16]) -> Option<u32> {
    let (mut kind, mut id) = (0, [0u16; 512]);
    let (mut len, mut node, mut parent) = (size_of_val(&id) as u32, 0, 0);
    // SAFETY: `disk` ends with a zero, the buffer is as long as said, the rest are numbers.
    unsafe {
        let key = &DEVPKEY_Device_InstanceId;
        let to = id.as_mut_ptr().cast::<u8>();
        let ok = CM_Get_Device_Interface_PropertyW(disk.as_ptr(), key, &mut kind, to, &mut len, 0)
            == CR_SUCCESS
            && CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) == CR_SUCCESS
            && CM_Get_Parent(&mut parent, node, 0) == CR_SUCCESS;
        ok.then_some(parent)
    }
}

/// With the program Windows has for it. 128 KB at a time suits long files.
pub fn format_card(at: &Path, name: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    can_eject(at)?;
    let letter = at.to_string_lossy();
    let letter = letter.trim_end_matches('\\');
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let is_letter = letter.len() == 2 && letter.ends_with(':');
    if !is_letter || system.to_uppercase().starts_with(&letter.to_uppercase()) {
        return Err("only a card with a drive letter can be formatted".into());
    }
    let out = std::process::Command::new(Path::new(&system).join("System32").join("format.com"))
        .args([letter, "/FS:exFAT", "/A:128K", "/Q", "/X", "/Y"])
        .arg(format!("/V:{name}"))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("format cannot be run: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let text = [out.stdout, out.stderr].concat();
    let text = String::from_utf8_lossy(&text);
    let last = text.lines().map(str::trim).rfind(|l| !l.is_empty());
    Err(last.unwrap_or("Windows did not say why").to_owned())
}
