//! Typed errors for `rr-intelligence`.

use std::fmt;

/// Everything that can go wrong while a script or a transcript is read or written.
#[derive(Debug)]
pub enum IntelligenceError {
    Io(std::io::Error),
    InvalidInput(String),
    Parser(String),
}

impl fmt::Display for IntelligenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::InvalidInput(msg) => write!(f, "invalid input: {msg}"),
            Self::Parser(msg) => write!(f, "parser error: {msg}"),
        }
    }
}

impl std::error::Error for IntelligenceError {}

impl From<std::io::Error> for IntelligenceError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

/// Convenience result alias for `rr-intelligence`.
pub type Result<T> = std::result::Result<T, IntelligenceError>;
