//! Silent, non-blocking update check (Q27) with 100% Zero Telemetry guarantee (Q28).
//!
//! Strictly performs a read-only release metadata lookup when enabled and online;
//! NEVER sends machine identifiers/analytics, NEVER auto-downloads, and NEVER auto-installs.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{DiagnosticsError, Result};
use crate::semver::parse_semver;

/// Default public GitHub releases API endpoint (read-only, zero telemetry).
pub const DEFAULT_UPDATE_ENDPOINT: &str =
    "https://api.github.com/repos/MalcolmWegg/resonate-recorder/releases/latest";
/// Default short network timeout so startup checks never stall.
pub const DEFAULT_UPDATE_TIMEOUT_MS: u64 = 3000;

/// Downloadable release asset descriptor (`.msi`, `.exe`, `-portable.zip`, `SHA256SUMS.txt`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size_bytes: u64,
}

/// Parsed release metadata returned by Forgejo, GitHub, or static `latest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag_name: String,
    pub release_url: String,
    pub published_at: String,
    pub notes_summary: String,
    pub prerelease: bool,
    pub assets: Vec<ReleaseAsset>,
}

/// Configuration for silent non-blocking update check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateConfig {
    pub enabled: bool,
    pub current_version: String,
    pub endpoint_url: String,
    pub timeout_ms: u64,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            current_version: env!("CARGO_PKG_VERSION").to_owned(),
            endpoint_url: DEFAULT_UPDATE_ENDPOINT.to_owned(),
            timeout_ms: DEFAULT_UPDATE_TIMEOUT_MS,
        }
    }
}

/// Result of a non-blocking update check (never auto-downloads or auto-installs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum UpdateCheckResult {
    UpToDate {
        current_version: String,
        latest_version: String,
    },
    UpdateAvailable {
        current_version: String,
        release: ReleaseInfo,
    },
    OfflineSkipped {
        reason: String,
    },
    Disabled,
}

/// Parse Forgejo/Gitea/GitHub `/releases/latest` JSON or static `latest.json`.
pub fn parse_release_json(raw: &str) -> Result<ReleaseInfo> {
    let v: serde_json::Value = serde_json::from_str(raw)
        .map_err(|e| DiagnosticsError::InvalidConfig(format!("invalid release json: {e}")))?;

    let tag_name = v
        .get("tag_name")
        .or_else(|| v.get("version"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            DiagnosticsError::InvalidConfig("release json missing tag_name/version".to_owned())
        })?
        .to_owned();

    let parsed = parse_semver(&tag_name)?;
    let version = match &parsed.pre {
        Some(p) => format!("{}.{}.{}-{p}", parsed.major, parsed.minor, parsed.patch),
        None => format!("{}.{}.{}", parsed.major, parsed.minor, parsed.patch),
    };

    let release_url = str_field(&v, &["html_url", "release_url"]);
    let published_at = str_field(&v, &["published_at"]);
    let notes_summary = str_field(&v, &["body", "notes"])
        .lines()
        .take(4)
        .collect::<Vec<_>>()
        .join("\n");
    let prerelease = v
        .get("prerelease")
        .and_then(|x| x.as_bool())
        .unwrap_or(parsed.pre.is_some());

    let mut assets = Vec::new();
    if let Some(arr) = v.get("assets").and_then(|x| x.as_array()) {
        for item in arr {
            let name = str_field(item, &["name"]);
            let download_url = str_field(item, &["browser_download_url", "download_url"]);
            let size_bytes = item.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
            if !name.is_empty() && !download_url.is_empty() {
                assets.push(ReleaseAsset {
                    name,
                    download_url,
                    size_bytes,
                });
            }
        }
    }

    Ok(ReleaseInfo {
        version,
        tag_name,
        release_url,
        published_at,
        notes_summary,
        prerelease,
        assets,
    })
}

/// Compare `current_version` against a fetched `ReleaseInfo`.
pub fn evaluate_release(current_version: &str, release: ReleaseInfo) -> Result<UpdateCheckResult> {
    let cur = parse_semver(current_version)?;
    let latest = parse_semver(&release.version)?;
    if latest > cur {
        Ok(UpdateCheckResult::UpdateAvailable {
            current_version: current_version.to_owned(),
            release,
        })
    } else {
        Ok(UpdateCheckResult::UpToDate {
            current_version: current_version.to_owned(),
            latest_version: release.version,
        })
    }
}

/// Execute a silent, zero-telemetry update check. Network failures degrade to `OfflineSkipped`.
pub fn check_for_update(config: &UpdateConfig) -> UpdateCheckResult {
    if !config.enabled {
        return UpdateCheckResult::Disabled;
    }
    let timeout = Duration::from_millis(config.timeout_ms.clamp(250, 10_000));
    let body = match fetch_release_json(&config.endpoint_url, timeout) {
        Ok(b) => b,
        Err(reason) => return UpdateCheckResult::OfflineSkipped { reason },
    };
    let release = match parse_release_json(&body) {
        Ok(r) => r,
        Err(err) => {
            return UpdateCheckResult::OfflineSkipped {
                reason: err.to_string(),
            }
        }
    };
    match evaluate_release(&config.current_version, release) {
        Ok(res) => res,
        Err(err) => UpdateCheckResult::OfflineSkipped {
            reason: err.to_string(),
        },
    }
}

/// Run `check_for_update` on a detached background thread so startup never blocks.
pub fn spawn_silent_update_check<F>(config: UpdateConfig, on_done: F)
where
    F: FnOnce(UpdateCheckResult) + Send + 'static,
{
    let _ = std::thread::Builder::new()
        .name("rr-update-check".to_owned())
        .spawn(move || {
            let result = check_for_update(&config);
            on_done(result);
        });
}

fn str_field(v: &serde_json::Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|k| v.get(*k).and_then(|x| x.as_str()))
        .unwrap_or("")
        .to_owned()
}

fn fetch_release_json(url: &str, timeout: Duration) -> std::result::Result<String, String> {
    if let Some(rest) = url.strip_prefix("http://") {
        return fetch_plain_http(rest, timeout);
    }
    if !url.starts_with("https://") {
        return Err(format!("unsupported update endpoint scheme: {url}"));
    }
    let secs = timeout.as_secs().max(1).to_string();
    let output = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--location",
            "--max-time",
            &secs,
            "--header",
            "Accept: application/json",
            "--user-agent",
            "ResonateRecorder-UpdateCheck",
            url,
        ])
        .output()
        .map_err(|e| format!("offline or curl unavailable: {e}"))?;

    if !output.status.success() {
        return Err("offline or release endpoint unreachable".to_owned());
    }
    String::from_utf8(output.stdout).map_err(|e| format!("invalid UTF-8 response: {e}"))
}

fn fetch_plain_http(
    url_without_scheme: &str,
    timeout: Duration,
) -> std::result::Result<String, String> {
    let (host_port, path) = match url_without_scheme.find('/') {
        Some(idx) => (&url_without_scheme[..idx], &url_without_scheme[idx..]),
        None => (url_without_scheme, "/"),
    };
    let addr_str = if host_port.contains(':') {
        host_port.to_owned()
    } else {
        format!("{host_port}:80")
    };
    let addr = addr_str
        .to_socket_addrs()
        .map_err(|e| format!("dns error: {e}"))?
        .next()
        .ok_or_else(|| "no socket address resolved".to_owned())?;
    let mut stream = TcpStream::connect_timeout(&addr, timeout)
        .map_err(|e| format!("offline/connect error: {e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    // In one piece: a server may answer and hang up before the last of several has arrived.
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host_port}\r\nAccept: application/json\r\nUser-Agent: ResonateRecorder-UpdateCheck\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| format!("write error: {e}"))?;

    let mut raw = Vec::new();
    stream
        .take(256 * 1024)
        .read_to_end(&mut raw)
        .map_err(|e| format!("read error: {e}"))?;
    let text = String::from_utf8(raw).map_err(|e| format!("utf8 error: {e}"))?;
    let (head, body) = text
        .split_once("\r\n\r\n")
        .or_else(|| text.split_once("\n\n"))
        .ok_or_else(|| "malformed HTTP response".to_owned())?;
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    if status != 200 {
        return Err(format!("HTTP {status} from update endpoint"));
    }
    Ok(body.to_owned())
}
