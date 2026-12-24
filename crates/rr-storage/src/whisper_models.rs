//! Verified 1-click offline Whisper model downloader & manager (Q53, `MIXER_JUDGMENT.md` §9).

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::checksum::hash_file_readback;
use crate::error::{Result, StorageError};
use crate::whisper_catalog::{
    find_whisper_model, status_for_spec, WhisperModelStatus, WHISPER_MODEL_CATALOG,
};

/// Maximum allowed download size (2 GiB safety ceiling).
pub const MAX_WHISPER_MODEL_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Inspect `models_dir` and return status entries for every catalog model.
pub fn list_whisper_models(models_dir: &Path) -> Vec<WhisperModelStatus> {
    WHISPER_MODEL_CATALOG
        .iter()
        .map(|spec| status_for_spec(models_dir, spec, None))
        .collect()
}

/// Install a model by streaming bytes from `reader` into an atomic `.part` file, verifying
/// SHA-256 (when provided), syncing to disk, and renaming into `models_dir`.
pub fn install_model_from_reader<R: Read>(
    models_dir: &Path,
    model_id: &str,
    reader: &mut R,
    expected_sha256: Option<&str>,
    max_bytes: u64,
) -> Result<WhisperModelStatus> {
    let spec = lookup_spec(model_id)?;
    fs::create_dir_all(models_dir)?;

    let final_path = models_dir.join(spec.filename);
    let part_path = models_dir.join(format!("{}.part", spec.filename));
    let (written_bytes, actual_sha256) = match stream_and_hash(&part_path, reader, max_bytes) {
        Ok(pair) => pair,
        Err(err) => {
            let _ = fs::remove_file(&part_path);
            return Err(err);
        }
    };

    if written_bytes == 0 {
        let _ = fs::remove_file(&part_path);
        return Err(StorageError::InvalidConfig(format!(
            "downloaded model '{model_id}' was empty"
        )));
    }

    if let Some(expected) = expected_sha256 {
        let normalized_expected = expected.trim().to_ascii_lowercase();
        if actual_sha256 != normalized_expected {
            let _ = fs::remove_file(&part_path);
            return Err(StorageError::ChecksumMismatch {
                path: final_path,
                expected: normalized_expected,
                actual: actual_sha256,
            });
        }
    }

    fs::rename(&part_path, &final_path)?;
    Ok(status_for_spec(models_dir, spec, Some(actual_sha256)))
}

/// Download and atomically install a Whisper model from its canonical HTTPS URL or an explicit
/// `custom_url` (e.g., local studio LAN mirror or loopback test server).
pub fn download_whisper_model(
    models_dir: &Path,
    model_id: &str,
    custom_url: Option<&str>,
    expected_sha256: Option<&str>,
) -> Result<WhisperModelStatus> {
    let spec = lookup_spec(model_id)?;
    let url = match custom_url {
        Some(u) if !u.trim().is_empty() => u.trim().to_owned(),
        _ => spec.download_url(),
    };

    if let Some(rest) = url.strip_prefix("http://") {
        let mut reader = open_plain_http_stream(rest)?;
        return install_model_from_reader(
            models_dir,
            model_id,
            &mut reader,
            expected_sha256,
            MAX_WHISPER_MODEL_BYTES,
        );
    }

    if !url.starts_with("https://") {
        return Err(StorageError::InvalidConfig(format!(
            "unsupported Whisper model URL scheme: '{url}'"
        )));
    }

    let child = curl()
        .args([
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--connect-timeout",
            "10",
            // Give up when nothing has come for half a minute.
            "--speed-limit",
            "1000",
            "--speed-time",
            "30",
            &url,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    install_model_from_reader(
        models_dir,
        model_id,
        &mut CurlOutput(child),
        expected_sha256,
        MAX_WHISPER_MODEL_BYTES,
    )
}

/// The computer's own download program, without a black window flashing up on Windows.
pub(crate) fn curl() -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new("curl");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// What curl said, or how it ended when it was stopped before it could say anything.
pub(crate) fn why_curl_stopped(said: &[u8], status: std::process::ExitStatus) -> String {
    match String::from_utf8_lossy(said).trim() {
        "" => format!("it was stopped before it was complete, {status}"),
        said => said.to_owned(),
    }
}

/// What curl fetches. A download that breaks off ends in an error and not like a complete
/// file, so it never replaces a model that is already there.
struct CurlOutput(Child);

impl Read for CurlOutput {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = match &mut self.0.stdout {
            Some(out) => out.read(buf)?,
            None => 0,
        };
        if n > 0 || buf.is_empty() {
            return Ok(n);
        }
        let status = self.0.wait()?;
        if status.success() {
            return Ok(0);
        }
        let mut said = Vec::new();
        if let Some(err) = &mut self.0.stderr {
            let _ = err.read_to_end(&mut said);
        }
        let why = why_curl_stopped(&said, status);
        Err(std::io::Error::other(format!(
            "model download failed: {why}"
        )))
    }
}

impl Drop for CurlOutput {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Remove an installed Whisper model file (and any leftover `.part` file) from `models_dir`.
pub fn remove_whisper_model(models_dir: &Path, model_id: &str) -> Result<bool> {
    let spec = lookup_spec(model_id)?;
    let final_path = models_dir.join(spec.filename);
    let part_path = models_dir.join(format!("{}.part", spec.filename));
    if part_path.exists() {
        let _ = fs::remove_file(&part_path);
    }
    if final_path.exists() {
        fs::remove_file(&final_path)?;
        return Ok(true);
    }
    Ok(false)
}

/// Compute read-back SHA-256 of an installed model and optionally verify against `expected_sha256`.
pub fn verify_installed_model(
    models_dir: &Path,
    model_id: &str,
    expected_sha256: Option<&str>,
) -> Result<String> {
    let spec = lookup_spec(model_id)?;
    let path = models_dir.join(spec.filename);
    let sums = hash_file_readback(&path)?;
    if let Some(expected) = expected_sha256 {
        let normalized = expected.trim().to_ascii_lowercase();
        if sums.sha256_hex != normalized {
            return Err(StorageError::ChecksumMismatch {
                path,
                expected: normalized,
                actual: sums.sha256_hex,
            });
        }
    }
    Ok(sums.sha256_hex)
}

fn lookup_spec(model_id: &str) -> Result<&'static crate::whisper_catalog::WhisperModelSpec> {
    find_whisper_model(model_id).ok_or_else(|| {
        StorageError::InvalidConfig(format!("unknown Whisper model id '{model_id}'"))
    })
}

fn stream_and_hash<R: Read>(
    part_path: &Path,
    reader: &mut R,
    max_bytes: u64,
) -> Result<(u64, String)> {
    let mut out = File::create(part_path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;

    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > max_bytes {
            return Err(StorageError::InvalidConfig(format!(
                "download exceeded safety limit of {max_bytes} bytes"
            )));
        }
        out.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
    }
    out.sync_all()?;
    Ok((total, hex_lower(&hasher.finalize())))
}

fn open_plain_http_stream(url_without_scheme: &str) -> Result<BufReader<TcpStream>> {
    let (host_port, path) = match url_without_scheme.find('/') {
        Some(idx) => (&url_without_scheme[..idx], &url_without_scheme[idx..]),
        None => (url_without_scheme, "/"),
    };
    let addr = if host_port.contains(':') {
        host_port.to_owned()
    } else {
        format!("{host_port}:80")
    };
    let mut stream = TcpStream::connect(&addr)?;
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    // In one piece: a server may answer and hang up before the last of several has arrived.
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\nUser-Agent: ResonateRecorder\r\n\r\n"
    );
    stream.write_all(request.as_bytes())?;
    stream.flush()?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader.read_line(&mut status_line)?;
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    if status_code != 200 {
        return Err(StorageError::InvalidConfig(format!(
            "HTTP error {status_code} downloading from http://{url_without_scheme}"
        )));
    }
    loop {
        let mut header = String::new();
        let read = reader.read_line(&mut header)?;
        if read == 0 || header == "\r\n" || header == "\n" {
            break;
        }
    }
    Ok(reader)
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    #[test]
    fn a_stopped_download_says_so() {
        let killed = std::process::ExitStatus::from_raw(9);
        let why = why_curl_stopped(b"", killed);
        assert!(why.contains("stopped") && why.contains("signal"), "{why}");
        assert_eq!(
            why_curl_stopped(b"curl: (6) no host\n", killed),
            "curl: (6) no host"
        );
    }
}
