//! Typed error definitions for `rr-control`.

use std::fmt;
use std::io;

/// Unified error type returned across all `rr-control` protocols and adapters.
#[derive(Debug)]
pub enum ControlError {
    Io(io::Error),
    Protocol(String),
    AuthDenied(String),
    /// Too many wrong PINs: logins refused for this many more seconds.
    RateLimited(u64),
    InvalidRoute(String),
    ChannelClosed,
    Serialization(String),
}

impl fmt::Display for ControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "control I/O error: {err}"),
            Self::Protocol(msg) => write!(f, "control protocol error: {msg}"),
            Self::AuthDenied(msg) => write!(f, "control auth denied: {msg}"),
            Self::RateLimited(secs) => {
                write!(f, "too many wrong PINs; try again in {secs} s")
            }
            Self::InvalidRoute(msg) => write!(f, "invalid control route: {msg}"),
            Self::ChannelClosed => write!(f, "control dispatch channel closed"),
            Self::Serialization(msg) => write!(f, "serialization error: {msg}"),
        }
    }
}

impl std::error::Error for ControlError {}

impl From<io::Error> for ControlError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<serde_json::Error> for ControlError {
    fn from(err: serde_json::Error) -> Self {
        Self::Serialization(err.to_string())
    }
}

/// Crate-wide `Result` alias.
pub type Result<T> = std::result::Result<T, ControlError>;
