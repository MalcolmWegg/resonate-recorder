//! Live script-follow pack: the streaming speech recogniser used to follow the sides
//! while rolling (sherpa-onnx C API + ONNX Runtime) and its small English model
//! (streaming Zipformer 20M int8, Apache-2.0, ~44 MB).
//!
//! Nothing is bundled with the app: the user installs the pack from the model manager.
//! Every download is pinned to an exact upstream file and SHA-256, written to a `.part`
//! file, verified, then moved into `<models>/live-follow/`. Libraries come from the
//! official k2-fsa/sherpa-onnx v2.0.4 release; the model from the matching Hugging Face
//! repository. An unsupported platform reports `supported: false` and the app keeps the
//! meter-only follow.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{Result, StorageError};
use crate::whisper_models::{curl, why_curl_stopped};

/// sherpa-onnx release the bindings in the desktop app were checked against.
pub const SHERPA_ONNX_VERSION: &str = "2.0.4";
const RELEASE_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.4";
const MODEL_URL: &str =
    "https://huggingface.co/csukuangfj/sherpa-onnx-streaming-zipformer-en-20M-2023-02-17/resolve/main";
const MAX_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;

/// Model files: (upstream name, SHA-256, local name).
const MODEL_FILES: &[(&str, &str, &str)] = &[
    (
        "encoder-epoch-99-avg-1.int8.onnx",
        "3810755ce7c3ab26b42a8bcf39d191308fa27fb0f53358823ba46141d03b7eb3",
        "encoder.int8.onnx",
    ),
    (
        "decoder-epoch-99-avg-1.int8.onnx",
        "21e2a2acd961b3ac72f55be2f10f1a285e1b0b0ba010d7c0b6eab141411b163c",
        "decoder.int8.onnx",
    ),
    (
        "joiner-epoch-99-avg-1.int8.onnx",
        "e085d73b593cf9b0707f370dbd656d58327d3fe36d80d849202ef81df02cb01e",
        "joiner.int8.onnx",
    ),
    (
        "tokens.txt",
        "49e3c2646595fd907228b3c6787069658f67b17377c60aeb8619c4551b2316fb",
        "tokens.txt",
    ),
];

struct LibArchive {
    name: &'static str,
    sha256: &'static str,
    /// The C API library first, then its ONNX Runtime dependencies.
    libs: &'static [&'static str],
}

fn lib_archive() -> Option<LibArchive> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(LibArchive {
            name: "sherpa-onnx-v2.0.4-linux-x64-shared-lib",
            sha256: "aa6c181dc00285bb56ad0c9d7dcce77e536d44e265f96cb87da29cc8761ab242",
            libs: &["libsherpa-onnx-c-api.so", "libonnxruntime.so"],
        })
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some(LibArchive {
            name: "sherpa-onnx-v2.0.4-win-x64-shared-MT-Release-lib",
            sha256: "895a0160132486804490370626028fc97eac9c2fa3fcf6284b838ebbe4d15050",
            libs: &[
                "sherpa-onnx-c-api.dll",
                "onnxruntime.dll",
                "onnxruntime_providers_shared.dll",
            ],
        })
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(LibArchive {
            name: "sherpa-onnx-v2.0.4-osx-arm64-shared-lib",
            sha256: "9a4eed2cc5315d1de1edd5bba8c826605f1c2e319410c50c900f1b5df172751c",
            libs: &["libsherpa-onnx-c-api.dylib", "libonnxruntime.dylib"],
        })
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some(LibArchive {
            name: "sherpa-onnx-v2.0.4-osx-x64-shared-lib",
            sha256: "eeec93f462987619adfa83799fecf81c7a919566909948f2bbfc241fba706397",
            libs: &["libsherpa-onnx-c-api.dylib", "libonnxruntime.dylib"],
        })
    } else {
        None
    }
}

/// Where the pack lives and whether it is complete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveFollowPackStatus {
    pub supported: bool,
    pub installed: bool,
    pub version: String,
    pub lib_dir: PathBuf,
    pub model_dir: PathBuf,
    /// Libraries to load, C API first (empty when unsupported).
    pub libs: Vec<PathBuf>,
    /// What is on the drive so far, a download that is under way included.
    pub bytes_on_disk: u64,
}

impl LiveFollowPackStatus {
    pub fn model_file(&self, local_name: &str) -> PathBuf {
        self.model_dir.join(local_name)
    }
}

pub fn live_follow_dir(models_dir: &Path) -> PathBuf {
    models_dir.join("live-follow")
}

fn folder_size(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => folder_size(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

pub fn live_follow_pack_status(models_dir: &Path) -> LiveFollowPackStatus {
    let root = live_follow_dir(models_dir);
    let lib_dir = root.join("lib");
    let model_dir = root.join("model");
    let archive = lib_archive();
    let libs: Vec<PathBuf> = archive
        .as_ref()
        .map(|a| a.libs.iter().map(|l| lib_dir.join(l)).collect())
        .unwrap_or_default();
    let installed = archive.is_some()
        && root.join("pack.json").is_file()
        && libs.iter().all(|l| l.is_file())
        && MODEL_FILES
            .iter()
            .all(|(_, _, local)| model_dir.join(local).is_file());
    LiveFollowPackStatus {
        supported: archive.is_some(),
        installed,
        version: SHERPA_ONNX_VERSION.to_owned(),
        lib_dir,
        model_dir,
        libs,
        bytes_on_disk: folder_size(&root),
    }
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Is it worth trying again after `curl` ended like this? Not when the file is not there.
fn may_pass(code: Option<i32>, said: &str) -> bool {
    match code {
        // No name, no connection, cut off, too slow, no secure connection, nothing came.
        Some(5 | 6 | 7 | 18 | 28 | 35 | 52 | 55 | 56 | 92) => true,
        // The server answered with an error: busy or broken for the moment.
        Some(22) => ["error: 5", "error: 408", "error: 429"]
            .iter()
            .any(|e| said.contains(e)),
        _ => false,
    }
}

/// Download `url` to `dest` through a `.part` file, accepting it only on an exact SHA-256.
fn download_verified(url: &str, dest: &Path, sha256: &str) -> Result<()> {
    let part = dest.with_extension("part");
    // Not with curl's own `--retry`: the curl of Windows 11 (8.14.1) then reports success after
    // a failed download.
    let mut waits = [1, 2, 4].into_iter();
    loop {
        let out = curl()
            .args(["--fail", "--location", "--silent", "--show-error"])
            // Give up when nothing has come for half a minute.
            .args(["--speed-limit", "1000", "--speed-time", "30"])
            .args(["--connect-timeout", "15", "--max-filesize"])
            .arg(MAX_DOWNLOAD_BYTES.to_string())
            .arg("--output")
            .arg(&part)
            .arg(url)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()?;
        if out.status.success() {
            break;
        }
        let _ = fs::remove_file(&part);
        let why = why_curl_stopped(&out.stderr, out.status);
        match waits.next().filter(|_| may_pass(out.status.code(), &why)) {
            Some(secs) => std::thread::sleep(std::time::Duration::from_secs(secs)),
            None => return Err(StorageError::Download(format!("{why} ({url})"))),
        }
    }
    let actual = sha256_file(&part)?;
    if actual != sha256 {
        let _ = fs::remove_file(&part);
        return Err(StorageError::ChecksumMismatch {
            path: dest.to_path_buf(),
            expected: sha256.to_owned(),
            actual,
        });
    }
    fs::rename(&part, dest)?;
    Ok(())
}

/// Take the libraries out of the `.tar.bz2`. Done here and not by the computer's `tar`: the
/// one that comes with older Windows versions cannot read bzip2.
fn unpack_libs(tarball: impl Read, libs: &[&str], to: &Path) -> std::io::Result<()> {
    let mut missing: Vec<&str> = libs.to_vec();
    let mut tar = tar::Archive::new(bzip2::read::BzDecoder::new(tarball));
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        let Some(i) = missing
            .iter()
            .position(|l| path.file_name().is_some_and(|n| n == *l))
        else {
            continue;
        };
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let part = to.join(format!("{}.part", missing[i]));
        std::io::copy(&mut entry, &mut File::create(&part)?)?;
        fs::rename(&part, to.join(missing[i]))?;
        missing.remove(i);
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "{} is not in it",
            missing.join(", ")
        )))
    }
}

/// Download, verify and install the pack. Already-installed files are re-verified, not
/// re-downloaded.
pub fn install_live_follow_pack(models_dir: &Path) -> Result<LiveFollowPackStatus> {
    let archive = lib_archive().ok_or_else(|| {
        StorageError::InvalidConfig("live script follow is not available on this platform".into())
    })?;
    let status = live_follow_pack_status(models_dir);
    let root = live_follow_dir(models_dir);
    fs::create_dir_all(&status.lib_dir)?;
    fs::create_dir_all(&status.model_dir)?;
    let _ = fs::remove_file(root.join("pack.json"));

    for (name, sha, local) in MODEL_FILES {
        let dest = status.model_dir.join(local);
        if dest.is_file() && sha256_file(&dest)? == *sha {
            continue;
        }
        download_verified(&format!("{MODEL_URL}/{name}"), &dest, sha)?;
    }

    if !status.libs.iter().all(|l| l.is_file()) {
        let tmp = root.join("download");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp)?;
        let tarball = tmp.join(format!("{}.tar.bz2", archive.name));
        download_verified(
            &format!("{RELEASE_URL}/{}.tar.bz2", archive.name),
            &tarball,
            archive.sha256,
        )?;
        let unpacked = unpack_libs(File::open(&tarball)?, archive.libs, &status.lib_dir);
        let _ = fs::remove_dir_all(&tmp);
        unpacked.map_err(|e| {
            StorageError::InvalidConfig(format!("could not unpack {}: {e}", archive.name))
        })?;
    }

    fs::write(
        root.join("pack.json"),
        format!("{{\"sherpaOnnx\":\"{SHERPA_ONNX_VERSION}\",\"model\":\"streaming-zipformer-en-20M-int8\"}}\n"),
    )?;
    Ok(live_follow_pack_status(models_dir))
}

/// Remove the pack (only the app's own `live-follow` folder).
pub fn remove_live_follow_pack(models_dir: &Path) -> Result<bool> {
    let root = live_follow_dir(models_dir);
    if !root.exists() {
        return Ok(false);
    }
    fs::remove_dir_all(&root)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_dir_is_not_installed() {
        let dir = std::env::temp_dir().join(format!("rr-lfp-{}", std::process::id()));
        let st = live_follow_pack_status(&dir);
        assert!(!st.installed);
        assert_eq!(st.supported, lib_archive().is_some());
        assert!(
            st.lib_dir.ends_with("live-follow/lib") || st.lib_dir.ends_with("live-follow\\lib")
        );
    }

    #[test]
    fn only_what_may_pass_is_tried_again() {
        let code = |c, said| may_pass(Some(c), said);
        assert!(code(6, "") && code(28, "") && code(56, ""));
        assert!(code(22, "curl: (22) The requested URL returned error: 503"));
        assert!(!code(
            22,
            "curl: (22) The requested URL returned error: 404"
        ));
        assert!(
            !code(37, "") && !may_pass(None, ""),
            "not there, or stopped"
        );
    }

    #[test]
    fn rejects_wrong_checksum() {
        let dir = std::env::temp_dir().join(format!("rr-lfp-sha-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let src = dir.join("src.bin");
        let _ = fs::write(&src, b"hello");
        let url = format!("file://{}", src.display());
        let dest = dir.join("dest.bin");
        let err = download_verified(&url, &dest, &"0".repeat(64));
        assert!(
            matches!(err, Err(StorageError::ChecksumMismatch { .. })),
            "{err:?}"
        );
        assert!(!dest.exists());
        let gone = download_verified(&format!("{url}.gone"), &dest, "").unwrap_err();
        let said = gone.to_string();
        assert!(said.starts_with("download failed: curl"), "{said}");
        assert!(said.ends_with(&format!("({url}.gone)")), "{said}");
        let ok = download_verified(
            &url,
            &dest,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
        );
        assert!(ok.is_ok(), "{ok:?}");
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod unpack_tests {
    use super::*;

    #[test]
    fn libraries_come_out_of_the_archive_without_the_computers_tar() {
        let dir = std::env::temp_dir().join(format!("rr-unpack-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut b = tar::Builder::new(bzip2::write::BzEncoder::new(
            Vec::new(),
            bzip2::Compression::fast(),
        ));
        for (name, data) in [
            ("x/lib/a.dll", "AAA"),
            ("x/lib/other.lib", "no"),
            ("x/lib/b.dll", "BB"),
        ] {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            b.append_data(&mut h, name, data.as_bytes()).unwrap();
        }
        let packed = b.into_inner().unwrap().finish().unwrap();
        unpack_libs(&packed[..], &["a.dll", "b.dll"], &dir).unwrap();
        assert_eq!(fs::read(dir.join("a.dll")).unwrap(), b"AAA");
        assert_eq!(fs::read(dir.join("b.dll")).unwrap(), b"BB");
        assert!(!dir.join("other.lib").exists());
        assert!(unpack_libs(&packed[..], &["c.dll"], &dir).is_err());
        assert!(unpack_libs(&packed[..packed.len() / 2], &["a.dll"], &dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
