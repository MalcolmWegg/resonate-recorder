//! How each system lets go of a drive. Nothing here ever forces: a program that still has a
//! file open on the drive keeps it.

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

pub use this::{can_eject, eject, mount_of};

pub const BUILT_IN: &str = "this drive is built into the computer and cannot be ejected";
pub const IN_USE: &str = "a program still has a file open on this drive. Close it and try again";
