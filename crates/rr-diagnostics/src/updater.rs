//! Silent, non-blocking update check (Q27) with 100% Zero Telemetry guarantee (Q28).
//!
//! Strictly performs a read-only release metadata lookup when enabled and online;
//! NEVER sends machine identifiers/analytics. Nothing is downloaded or installed unless the
//! user confirms it (`installer.rs`).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{DiagnosticsError, Result};
use crate::releases::{compare_with_newest, parse_release_list};
use crate::semver::parse_semver;

/// Default public GitHub releases API endpoint (read-only, zero telemetry). Not
/// `releases/latest`: GitHub leaves pre-releases out there and answers 404.
pub const DEFAULT_UPDATE_ENDPOINT: &str =
    "https://api.github.com/repos/MalcolmWegg/resonate-recorder/releases?per_page=10";
/// The check runs when it is asked for, away from the window.
pub const DEFAULT_UPDATE_TIMEOUT_MS: u64 = 10_000;

/// Downloadable release asset descriptor (`.msi`, `.exe`, `-portable.zip`, `SHA256SUMS.txt`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size_bytes: u64,
    /// Lower-case hex, as the release page gives it.
    #[serde(default)]
    pub sha256: Option<String>,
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
    /// Name this build was published under (`v0.1.5`, `v0.1.5-dev.16`), when it knows it.
    pub build: Option<String>,
    pub endpoint_url: String,
    pub timeout_ms: u64,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            current_version: env!("CARGO_PKG_VERSION").to_owned(),
            build: None,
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
    parse_release_value(&v)
}

pub(crate) fn parse_release_value(v: &serde_json::Value) -> Result<ReleaseInfo> {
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

    let release_url = str_field(v, &["html_url", "release_url"]);
    let published_at = str_field(v, &["published_at"]);
    let notes_summary = str_field(v, &["body", "notes"])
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
                    sha256: str_field(item, &["digest"])
                        .strip_prefix("sha256:")
                        .map(str::to_ascii_lowercase),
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
    parse_release_list(&body)
        .and_then(|list| {
            compare_with_newest(&config.current_version, config.build.as_deref(), list)
        })
        .unwrap_or_else(|err| UpdateCheckResult::OfflineSkipped {
            reason: err.to_string(),
        })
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

/// The download program every Windows, macOS and Linux desktop comes with.
pub(crate) fn curl() -> Command {
    #[allow(unused_mut)]
    let mut curl = Command::new("curl");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no black window flashing up.
        curl.creation_flags(0x0800_0000);
    }
    curl
}

fn fetch_release_json(url: &str, timeout: Duration) -> std::result::Result<String, String> {
    if let Some(rest) = url.strip_prefix("http://") {
        return fetch_plain_http(rest, timeout);
    }
    if !url.starts_with("https://") {
        return Err(format!("unsupported update endpoint scheme: {url}"));
    }
    let secs = timeout.as_secs().max(1).to_string();
    let output = curl()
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
        .map_err(|e| format!("the download program curl did not start: {e}"))?;

    if !output.status.success() {
        return Err(match output.status.code() {
            Some(22) => "the release page answered with an error, try again later".to_owned(),
            Some(28) => "the release page did not answer in time".to_owned(),
            _ => "no connection to the release page".to_owned(),
        });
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
