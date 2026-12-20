use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;

use rr_diagnostics::{
    check_for_update, parse_release_json, parse_semver, spawn_silent_update_check,
    UpdateCheckResult, UpdateConfig,
};

#[test]
fn semver_ordering_and_release_json_parsing() {
    let v_pre = parse_semver("v0.2.0-rc.1").expect("parse pre");
    let v_rel = parse_semver("0.2.0").expect("parse rel");
    let v_one = parse_semver("1.0.0").expect("parse 1.0");
    assert!(v_pre < v_rel);
    assert!(v_rel < v_one);

    let json = r#"{
      "tag_name": "v0.2.0",
      "html_url": "https://github.com/MalcolmWegg/resonate-recorder/releases/tag/v0.2.0",
      "published_at": "2026-12-20T00:00:00Z",
      "prerelease": true,
      "body": "Windows MSI + Portable ZIP\nWhisper model downloader",
      "assets": [
        {
          "name": "ResonateRecorder_0.2.0_x64_en-US.msi",
          "browser_download_url": "https://github.com/MalcolmWegg/resonate-recorder/releases/download/v0.2.0/ResonateRecorder.msi",
          "size": 19500000
        }
      ]
    }"#;
    let info = parse_release_json(json).expect("parse release json");
    assert_eq!(info.version, "0.2.0");
    assert!(info.prerelease);
    assert_eq!(info.assets.len(), 1);
    assert_eq!(info.assets[0].size_bytes, 19_500_000);
}

#[test]
fn silent_update_check_detects_update_with_zero_telemetry_and_offline_grace() {
    // 1. Disabled config skips network completely
    let disabled = check_for_update(&UpdateConfig {
        enabled: false,
        ..UpdateConfig::default()
    });
    assert_eq!(disabled, UpdateCheckResult::Disabled);

    // 2. Local loopback mock server verifies zero telemetry headers/query params
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("addr");
    let (req_tx, req_rx) = mpsc::channel::<String>();

    let server = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
            let mut req_buf = Vec::with_capacity(512);
            let mut chunk = [0u8; 512];
            while req_buf.len() < 4096 {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        req_buf.extend_from_slice(&chunk[..n]);
                        if req_buf.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                }
            }
            let req_text = String::from_utf8_lossy(&req_buf).into_owned();
            let _ = req_tx.send(req_text);
            let body = r#"{"tag_name":"v0.2.0","html_url":"https://example.invalid/r","published_at":"2026-12-20","body":"Release notes","assets":[]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
            let _ = stream.shutdown(std::net::Shutdown::Write);
            let mut drain = [0u8; 64];
            let _ = stream.read(&mut drain);
        }
    });

    let cfg = UpdateConfig {
        enabled: true,
        current_version: "0.1.0".to_owned(),
        endpoint_url: format!("http://{addr}/releases/latest"),
        timeout_ms: 2000,
    };
    let (res_tx, res_rx) = mpsc::channel();
    spawn_silent_update_check(cfg, move |res| {
        let _ = res_tx.send(res);
    });

    let result = res_rx.recv().expect("async update result");
    server.join().expect("server thread");

    match result {
        UpdateCheckResult::UpdateAvailable {
            current_version,
            release,
        } => {
            assert_eq!(current_version, "0.1.0");
            assert_eq!(release.version, "0.2.0");
        }
        other => panic!("expected UpdateAvailable, got {other:?}"),
    }

    // Q28 Zero Telemetry assertion: no query string, no machine UUID/telemetry header
    let raw_req = req_rx.recv().expect("captured http request");
    assert!(raw_req.starts_with("GET /releases/latest HTTP/1.1"));
    assert!(!raw_req.contains('?'));
    assert!(!raw_req.to_ascii_lowercase().contains("x-machine-id"));

    // 3. Unreachable port degrades silently to OfflineSkipped (never errors/blocks)
    let offline = check_for_update(&UpdateConfig {
        enabled: true,
        current_version: "0.1.0".to_owned(),
        endpoint_url: "http://127.0.0.1:1/releases/latest".to_owned(),
        timeout_ms: 500,
    });
    assert!(matches!(offline, UpdateCheckResult::OfflineSkipped { .. }));
}
