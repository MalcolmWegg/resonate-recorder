//! Set Wi-Fi Security for HTTP/WS/OSC control servers (`docs/RELIABILITY_AND_DPC.md` §7,
//! `docs/MIXER_JUDGMENT.md` §6): localhost-only default, rotating 6-digit PIN + QR pairing URI,
//! Read-Only Monitor vs PIN-Protected Mixer Mode, and path traversal rejection.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::{ControlError, Result};

/// Default HTTP/WS Stream Deck & Web Companion port (`SPEC.md` §2.2.6).
pub const DEFAULT_HTTP_PORT: u16 = 8080;
/// Default OSC server UDP port.
pub const DEFAULT_OSC_PORT: u16 = 9000;

/// Network bind mode: strictly localhost by default (`RELIABILITY_AND_DPC.md` §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BindMode {
    /// Bind strictly to `127.0.0.1` (default, zero LAN exposure).
    #[default]
    LocalhostOnly,
    /// Explicit user opt-in to bind `0.0.0.0` for Boom Op / iPad LAN Web Companion.
    LanOptIn,
}

impl BindMode {
    pub const fn bind_ip(self) -> IpAddr {
        match self {
            Self::LocalhostOnly => IpAddr::V4(Ipv4Addr::LOCALHOST),
            Self::LanOptIn => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        }
    }
}

/// Access privilege granted to an HTTP/WS client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompanionRole {
    /// Boom Op / Script Supervisor: read-only status, TC, REC banner, and Sides view.
    ReadOnlyMonitor,
    /// Mixer on iPad/Stream Deck: full transport & metadata write access.
    MixerUnlocked,
}

/// Active PIN-authenticated session record.
#[derive(Debug, Clone)]
struct SessionEntry {
    role: CompanionRole,
    expires_at: Instant,
}

/// Manages rotating 6-digit Mixer Mode PINs, QR pairing payloads, and active bearer tokens.
#[derive(Debug)]
pub struct CompanionAuth {
    bind_mode: BindMode,
    read_only_enabled: bool,
    pin: String,
    session_ttl: Duration,
    sessions: HashMap<String, SessionEntry>,
    wrong: HashMap<IpAddr, WrongPins>,
}

/// Wrong PINs in a row from one device.
#[derive(Debug, Clone, Copy, Default)]
struct WrongPins {
    count: u32,
    locked_until: Option<Instant>,
}

/// Wrong PINs tolerated from one device before it is locked out.
pub const PIN_FAILURES_BEFORE_LOCKOUT: u32 = 5;
/// Wrong PINs from all devices together before nobody new gets in for a while: somebody is
/// guessing with many addresses.
pub const PIN_FAILURES_OF_ALL: u32 = 60;
const LOCKOUT_BASE_SECS: u64 = 30;
const LOCKOUT_MAX_SECS: u64 = 15 * 60;

impl CompanionAuth {
    /// Create a new auth policy with a freshly generated 6-digit PIN.
    pub fn new(bind_mode: BindMode, read_only_enabled: bool) -> Self {
        Self {
            bind_mode,
            read_only_enabled,
            pin: generate_6digit_pin(),
            session_ttl: Duration::from_secs(12 * 3600),
            sessions: HashMap::new(),
            wrong: HashMap::new(),
        }
    }

    /// Create an auth policy with an explicit 6-digit PIN (useful for deterministic tests).
    pub fn with_pin(
        bind_mode: BindMode,
        read_only_enabled: bool,
        pin: impl Into<String>,
    ) -> Result<Self> {
        let pin_str = pin.into();
        if pin_str.len() != 6 || !pin_str.bytes().all(|b| b.is_ascii_digit()) {
            return Err(ControlError::AuthDenied(
                "companion PIN must be exactly 6 ASCII digits".into(),
            ));
        }
        Ok(Self {
            bind_mode,
            read_only_enabled,
            pin: pin_str,
            session_ttl: Duration::from_secs(12 * 3600),
            sessions: HashMap::new(),
            wrong: HashMap::new(),
        })
    }

    pub fn bind_mode(&self) -> BindMode {
        self.bind_mode
    }

    pub fn read_only_enabled(&self) -> bool {
        self.read_only_enabled
    }

    pub fn current_pin(&self) -> &str {
        &self.pin
    }

    /// Rotate the 6-digit PIN and revoke all previously issued LAN Mixer tokens.
    pub fn rotate_pin(&mut self) -> String {
        self.pin = generate_6digit_pin();
        self.sessions.clear();
        self.pin.clone()
    }

    /// Build a QR-scannable pairing URI for iPad/phone Companion setup.
    pub fn qr_pairing_uri(&self, host_port: &str) -> String {
        format!(
            "resonate://companion?url=http://{host_port}/companion&pin={}",
            self.pin
        )
    }

    /// Exchange the current 6-digit PIN for a Mixer Mode bearer token.
    /// After [`PIN_FAILURES_BEFORE_LOCKOUT`] consecutive wrong PINs every further attempt of
    /// that device — right or wrong — is refused for an exponentially growing window (30 s ..
    /// 15 min), so the 6-digit PIN cannot be brute-forced from the LAN. Other devices still get
    /// in: one mistyping visitor must not keep the boom op out.
    pub fn login_with_pin(&mut self, from: IpAddr, submitted_pin: &str) -> Result<String> {
        let now = Instant::now();
        let all: u32 = self.wrong.values().map(|w| w.count).sum();
        let until = if all >= PIN_FAILURES_OF_ALL {
            self.wrong.values().filter_map(|w| w.locked_until).max()
        } else {
            self.wrong.get(&from).and_then(|w| w.locked_until)
        };
        if let Some(until) = until.filter(|u| *u > now) {
            return Err(ControlError::RateLimited(
                until.saturating_duration_since(now).as_secs().max(1),
            ));
        }
        if !constant_time_eq(self.pin.as_bytes(), submitted_pin.trim().as_bytes()) {
            let wrong = self.wrong.entry(from).or_default();
            wrong.count = wrong.count.saturating_add(1);
            if wrong.count >= PIN_FAILURES_BEFORE_LOCKOUT {
                let exp = (wrong.count - PIN_FAILURES_BEFORE_LOCKOUT).min(5);
                let secs = (LOCKOUT_BASE_SECS << exp).min(LOCKOUT_MAX_SECS);
                wrong.locked_until = Some(now + Duration::from_secs(secs));
                return Err(ControlError::RateLimited(secs));
            }
            return Err(ControlError::AuthDenied("invalid 6-digit PIN".into()));
        }
        self.wrong.remove(&from);
        let token = Uuid::new_v4().to_string();
        self.sessions.insert(
            token.clone(),
            SessionEntry {
                role: CompanionRole::MixerUnlocked,
                expires_at: Instant::now() + self.session_ttl,
            },
        );
        Ok(token)
    }

    /// Resolve effective role for a request given client IP and optional Bearer token.
    pub fn authorize_request(
        &mut self,
        peer_is_loopback: bool,
        bearer_token: Option<&str>,
        requires_write: bool,
    ) -> Result<CompanionRole> {
        self.prune_expired();

        // Localhost Stream Deck / local Tauri calls in LocalhostOnly mode have direct Mixer access.
        if self.bind_mode == BindMode::LocalhostOnly && peer_is_loopback {
            return Ok(CompanionRole::MixerUnlocked);
        }

        if let Some(tok) = bearer_token {
            if let Some(entry) = self.sessions.get(tok) {
                if entry.role == CompanionRole::MixerUnlocked {
                    return Ok(CompanionRole::MixerUnlocked);
                }
            }
        }

        if !requires_write && self.read_only_enabled {
            return Ok(CompanionRole::ReadOnlyMonitor);
        }

        Err(ControlError::AuthDenied(
            "valid 6-digit PIN session token required for Mixer Mode".into(),
        ))
    }

    fn prune_expired(&mut self) {
        let now = Instant::now();
        self.sessions.retain(|_, v| v.expires_at > now);
    }
}

/// Strictly reject path-traversal attempts or filesystem-escape routes (`RELIABILITY_AND_DPC.md` §7).
pub fn validate_safe_route_path(raw_path: &str) -> Result<&str> {
    let path = raw_path.split('?').next().unwrap_or(raw_path);
    let lower = path.to_ascii_lowercase();
    if !path.starts_with('/')
        || path.contains("..")
        || path.contains('\\')
        || path.contains('\0')
        || lower.contains("%2e")
        || lower.contains("%2f")
        || lower.contains("%5c")
    {
        return Err(ControlError::InvalidRoute(format!(
            "rejected unsafe route path: {raw_path}"
        )));
    }
    Ok(path)
}

fn generate_6digit_pin() -> String {
    let mut hasher = Sha256::new();
    hasher.update(Uuid::new_v4().as_bytes());
    let digest = hasher.finalize();
    let val = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) % 1_000_000;
    format!("{val:06}")
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
