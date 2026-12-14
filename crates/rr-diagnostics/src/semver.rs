//! Minimal zero-dependency Semantic Version parser & comparator for release update checks.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use crate::error::{DiagnosticsError, Result};

/// Parsed semantic version (`major.minor.patch[-pre]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.cmp(b),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Parse a semver string (accepting an optional leading `v`).
pub fn parse_semver(raw: &str) -> Result<SemVer> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let (core, pre) = match trimmed.split_once('-') {
        Some((c, p)) => (c, Some(p.to_owned())),
        None => (trimmed, None),
    };
    let mut parts = core.split('.');
    let major = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .ok_or_else(|| DiagnosticsError::InvalidConfig(format!("invalid semver '{raw}'")))?;
    let minor = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .ok_or_else(|| DiagnosticsError::InvalidConfig(format!("invalid semver '{raw}'")))?;
    let patch = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .ok_or_else(|| DiagnosticsError::InvalidConfig(format!("invalid semver '{raw}'")))?;
    if parts.next().is_some() {
        return Err(DiagnosticsError::InvalidConfig(format!(
            "invalid semver '{raw}'"
        )));
    }
    Ok(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}
