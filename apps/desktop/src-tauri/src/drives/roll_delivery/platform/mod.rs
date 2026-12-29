//! How each system lets go of a drive. Nothing here ever forces: a program that still has a
//! file open on the drive keeps it.

use std::path::PathBuf;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as this;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
use mac as this;
#[cfg(windows)]
mod win;
#[cfg(windows)]
use win as this;

pub use this::{can_eject, eject, format_card, mount_of, mounted, volume_of};

/// A drive or card as it can be told from any other, whatever letter or folder it hangs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// Written on the drive itself when it was formatted.
    pub id: String,
    /// The name its owner gave it. Often empty.
    pub label: String,
    /// As the system calls it. Empty = it does not say.
    pub file_system: String,
    pub at: PathBuf,
}

pub const BUILT_IN: &str = "this drive is built into the computer and cannot be ejected";
pub const IN_USE: &str = "a program still has a file open on this drive. Close it and try again";
