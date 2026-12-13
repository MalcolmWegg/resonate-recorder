//! Typed errors for `rr-diagnostics`.

use std::fmt;

pub type Result<T> = std::result::Result<T, DiagnosticsError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiagnosticsError {
    InvalidConfig(String),
    Io(String),
    PlatformUnsupported(String),
}

impl fmt::Display for DiagnosticsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(m) => write!(f, "invalid diagnostics config: {m}"),
            Self::Io(m) => write!(f, "diagnostics I/O error: {m}"),
            Self::PlatformUnsupported(m) => write!(f, "unsupported platform operation: {m}"),
        }
    }
}

impl std::error::Error for DiagnosticsError {}

impl From<std::io::Error> for DiagnosticsError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}
