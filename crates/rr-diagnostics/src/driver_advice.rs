//! Whose driver it is, and what the operator can do about it, in plain words.

/// Beginnings of file names in small letters, whose they are, what to do.
type Known = (&'static [&'static str], &'static str, &'static str);

const KNOWN: &[Known] = &[
    (
        &[crate::etw_dpc::UNKNOWN_DRIVER],
        "",
        "Windows does not say which driver this was. Measure again.",
    ),
    (
        &["netw", "rtwl", "athw", "qcwlan", "qcamain", "bcmwl", "mtkwl", "mtkwecx", "nwifi", "vwifi"],
        "Wi-Fi",
        "Switch Wi-Fi off while recording.",
    ),
    (
        &["bth", "ibtusb", "btfilter"],
        "Bluetooth",
        "Switch Bluetooth off while recording.",
    ),
    (
        &["nvlddmkm"],
        "NVIDIA graphics",
        "Install the newest driver from NVIDIA. In the NVIDIA Control Panel set \"Power management mode\" to \"Prefer maximum performance\".",
    ),
    (
        &["igdkmd", "igfx"],
        "Intel graphics",
        "Install the newest graphics driver from the maker of the computer or from Intel.",
    ),
    (
        &["amdkmd", "atikmd"],
        "AMD graphics",
        "Install the newest graphics driver from the maker of the computer or from AMD.",
    ),
    (
        &["dxgkrnl", "dxgmms"],
        "Windows graphics",
        "Install the newest graphics driver. Close other programs that show video or 3D.",
    ),
    (
        &["e1c", "e1d", "e1i", "e1r", "e1y", "e2f", "rt640", "rt68", "rtux"],
        "network card",
        "Install the newest driver from the maker of the network card.",
    ),
    (
        &["ndis", "tcpip", "netio"],
        "Windows network",
        "Switch Wi-Fi off and measure again. If it is still here, install the newest driver of the network card.",
    ),
    (
        &["storport", "stornvme", "storahci", "iastor"],
        "drives",
        "Do not copy files while recording. Install the newest drive controller driver from the maker of the computer.",
    ),
    (
        &["usbaudio"],
        "USB sound of Windows",
        "Install the driver from the maker of the sound interface, if there is one. Plug it straight into the computer.",
    ),
    (
        &["usbxhci", "usbehci", "usbport", "usbhub", "ucx01000"],
        "USB",
        "Unplug USB devices you do not need. Plug the sound interface straight into the computer, not into a hub.",
    ),
    (
        &["hdaudbus", "hdaudio", "portcls", "rtkvhd"],
        "built-in sound",
        "Install the newest sound driver from the maker of the computer.",
    ),
    (
        &["acpi.sys"],
        "power and battery",
        "Keep the computer on mains power. Install the newest BIOS from its maker.",
    ),
    (
        &["ntoskrnl", "ntkrnl", "hal.dll", "wdf01000"],
        "Windows, for another driver",
        "Windows does not say for which one. Unplug devices you do not need, one at a time, and measure again.",
    ),
];

/// Whose driver it is (empty if that is not known), and what to do.
pub fn advice_for_driver(file_name: &str) -> (&'static str, &'static str) {
    let name = file_name.to_ascii_lowercase();
    KNOWN
        .iter()
        .find(|(starts, _, _)| starts.iter().any(|s| name.starts_with(s)))
        .map(|(_, whose, advice)| (*whose, *advice))
        .unwrap_or((
            "",
            "Look the file name up to see which device it belongs to, and install the newest driver from its maker.",
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_common_ones() {
        for (file, whose) in [
            ("Netwtw10.sys", "Wi-Fi"),
            ("NETwNs64.sys", "Wi-Fi"),
            ("netio.sys", "Windows network"),
            ("ndis.sys", "Windows network"),
            ("BTHport.sys", "Bluetooth"),
            ("nvlddmkm.sys", "NVIDIA graphics"),
            ("igdkmdn64.sys", "Intel graphics"),
            ("rt640x64.sys", "network card"),
            ("RTKVHD64.sys", "built-in sound"),
            ("usbaudio2.sys", "USB sound of Windows"),
            ("USBXHCI.SYS", "USB"),
            ("ACPI.sys", "power and battery"),
            ("acpiex.sys", ""),
            ("Wdf01000.sys", "Windows, for another driver"),
            ("something.sys", ""),
        ] {
            assert_eq!(advice_for_driver(file).0, whose, "{file}");
            assert!(!advice_for_driver(file).1.is_empty());
        }
    }
}
