use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;

use rr_storage::{
    download_whisper_model, init_portable_bundle_dir, install_model_from_reader,
    list_whisper_models, load_profile_json, remove_whisper_model, resolve_runtime_paths,
    save_profile_json, verify_installed_model, RuntimeMode, StorageError, PORTABLE_FLAG_FILENAME,
    PORTABLE_README_FILENAME,
};
use sha2::{Digest, Sha256};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rr_m6_{name}_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn portable_flag_and_strict_nda_path_resolution() {
    let exe_dir = temp_dir("exe_mode");
    let proj_dir = temp_dir("nda_proj");

    // 1. Installed default when no portable.flag exists
    let installed = resolve_runtime_paths(&exe_dir, Some(&proj_dir), false);
    assert_eq!(installed.mode, RuntimeMode::Installed);
    assert!(installed.uses_appdata);

    // 2. Portable bundle init creates portable.flag + README-PORTABLE.txt + subdirs
    let portable = init_portable_bundle_dir(&exe_dir, "0.1.0").expect("init portable");
    assert_eq!(portable.mode, RuntimeMode::Portable);
    assert!(!portable.uses_appdata);
    assert!(exe_dir.join(PORTABLE_FLAG_FILENAME).is_file());
    assert!(exe_dir.join(PORTABLE_README_FILENAME).is_file());
    assert!(portable.models_dir.is_dir());
    assert!(portable.profiles_dir.is_dir());

    // 3. Q54 Strict Studio NDA overrides Portable/Installed into project folder only
    let nda = resolve_runtime_paths(&exe_dir, Some(&proj_dir), true);
    assert_eq!(nda.mode, RuntimeMode::StrictNda);
    assert!(!nda.uses_appdata);
    assert!(nda.root_dir.starts_with(&proj_dir));

    let _ = std::fs::remove_dir_all(&exe_dir);
    let _ = std::fs::remove_dir_all(&proj_dir);
}

#[test]
fn profile_json_roundtrip_and_validation() {
    let dir = temp_dir("profile_json");
    let path = dir.join("resonate-profile.json");

    let raw = r#"{"schema":"resonate-profile/v1","uiScale":115,"theme":"sun"}"#;
    save_profile_json(&path, raw).expect("save valid profile");
    let loaded = load_profile_json(&path).expect("load profile");
    assert!(loaded.contains("\"uiScale\": 115"));

    let bad = save_profile_json(&path, "[1, 2, 3]");
    assert!(matches!(bad, Err(StorageError::InvalidConfig(_))));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn whisper_model_catalog_install_sha256_verify_and_mock_http_download() {
    let models_dir = temp_dir("whisper_models");

    // Q53 catalog check: base.en recommended default + multilingual base/small available
    let catalog = list_whisper_models(&models_dir);
    assert!(catalog
        .iter()
        .any(|m| m.id == "base.en" && m.recommended_default && !m.installed));
    assert!(catalog
        .iter()
        .any(|m| m.id == "base" && m.language == "multi"));
    assert!(catalog
        .iter()
        .any(|m| m.id == "small" && m.language == "multi"));

    // Checksum mismatch MUST reject and clean up .part without creating final model file
    let sample_bytes = b"GGML_MOCK_WHISPER_WEIGHTS_V1_0123456789".to_vec();
    let expected_hash = sha256_hex(&sample_bytes);
    let mismatch = install_model_from_reader(
        &models_dir,
        "tiny.en",
        &mut sample_bytes.as_slice(),
        Some("0000000000000000000000000000000000000000000000000000000000000000"),
        1024 * 1024,
    );
    assert!(matches!(
        mismatch,
        Err(StorageError::ChecksumMismatch { .. })
    ));
    assert!(!models_dir.join("ggml-tiny.en.bin").exists());
    assert!(!models_dir.join("ggml-tiny.en.bin.part").exists());

    // End-to-end HTTP download from local loopback mock server with SHA-256 verification
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let payload_for_server = sample_bytes.clone();
    let server = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut req = [0u8; 512];
            let n = stream.read(&mut req).unwrap_or(0);
            assert!(req[..n].ends_with(b"\r\n\r\n"), "request came in pieces");
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload_for_server.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&payload_for_server);
            let _ = stream.flush();
            let _ = stream.shutdown(std::net::Shutdown::Write);
            let mut drain = [0u8; 64];
            let _ = stream.read(&mut drain);
        }
    });

    let url = format!("http://{addr}/ggml-base.en.bin");
    let installed =
        download_whisper_model(&models_dir, "base.en", Some(&url), Some(&expected_hash))
            .expect("download & verify base.en");
    server.join().expect("server thread");

    assert!(installed.installed);
    assert_eq!(installed.actual_bytes, sample_bytes.len() as u64);
    assert_eq!(installed.sha256.as_deref(), Some(expected_hash.as_str()));

    let verified_hash =
        verify_installed_model(&models_dir, "base.en", Some(&expected_hash)).expect("verify");
    assert_eq!(verified_hash, expected_hash);

    // Removal cleans up the model
    assert!(remove_whisper_model(&models_dir, "base.en").expect("remove"));
    assert!(!models_dir.join("ggml-base.en.bin").exists());

    let _ = std::fs::remove_dir_all(&models_dir);
}

#[test]
fn a_failed_download_leaves_the_installed_model_alone() {
    let models_dir = temp_dir("model_kept");
    let good = vec![7u8; 4096];
    install_model_from_reader(&models_dir, "base.en", &mut &good[..], None, 1 << 20)
        .expect("installed before");
    // Nobody listens on this port.
    let free = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = free.local_addr().expect("addr");
    drop(free);
    let url = format!("https://{addr}/ggml-base.en.bin");
    let e = download_whisper_model(&models_dir, "base.en", Some(&url), None).expect_err("fails");
    assert!(e.to_string().contains("curl"), "says why: {e}");
    let kept = std::fs::read(models_dir.join("ggml-base.en.bin")).expect("still there");
    assert_eq!(kept, good);
    assert!(!models_dir.join("ggml-base.en.bin.part").exists());
    let _ = std::fs::remove_dir_all(&models_dir);
}
