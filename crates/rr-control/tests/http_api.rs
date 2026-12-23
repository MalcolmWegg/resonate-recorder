use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use crossbeam_channel::unbounded;
use rr_control::{
    BindMode, ControlAction, ControlStatus, HttpControlServer, HttpServerConfig, MetadataPatch,
};

fn send_http(addr: SocketAddr, req: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).expect("connect HTTP server");
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("set timeout");
    stream.write_all(req.as_bytes()).expect("write request");
    stream.flush().expect("flush");
    let mut buf = String::new();
    stream.read_to_string(&mut buf).expect("read response");
    let status: u16 = buf
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let body = buf.split_once("\r\n\r\n").map_or("", |(_, b)| b).to_owned();
    (status, body)
}

fn open_server() -> HttpControlServer {
    let (tx, _rx) = unbounded();
    let cfg = HttpServerConfig {
        bind_mode: BindMode::LocalhostOnly,
        port: 0,
        read_only_companion: true,
        initial_pin: None,
    };
    HttpControlServer::start(cfg, tx).expect("start HTTP server")
}

#[test]
fn an_endless_request_is_cut_off() {
    let server = open_server();
    let mut s = TcpStream::connect(server.local_addr()).expect("connect");
    s.set_write_timeout(Some(Duration::from_secs(2)))
        .expect("timeout");
    let (chunk, mut sent) = ([b'a'; 64 * 1024], 0usize);
    while sent < 64 << 20 {
        match s.write(&chunk) {
            Ok(n) => sent += n,
            Err(_) => break,
        }
    }
    assert!(sent < 64 << 20, "the cart keeps {sent} bytes in memory");
}

#[test]
fn a_web_site_cannot_read_the_cart() {
    let server = open_server();
    let addr = server.local_addr();
    let get = |host: &str, origin: &str| {
        let req = format!("GET /api/status HTTP/1.1\r\nHost: {host}\r\n{origin}\r\n");
        send_http(addr, &req).0
    };
    let own = addr.to_string();
    assert_eq!(get(&own, ""), 200, "Stream Deck");
    assert_eq!(get(&own, &format!("Origin: http://{own}\r\n")), 200);
    assert_eq!(get(&own, "Origin: https://evil.example\r\n"), 403);
    assert_eq!(get("evil.example:8787", ""), 403, "DNS rebinding");
}

#[test]
fn localhost_stream_deck_rest_endpoints_and_latency() {
    let (tx, rx) = unbounded();
    let cfg = HttpServerConfig {
        bind_mode: BindMode::LocalhostOnly,
        port: 0,
        read_only_companion: true,
        initial_pin: Some("424242".into()),
    };
    let server = HttpControlServer::start(cfg, tx).expect("start HTTP server");
    let addr = server.local_addr();
    assert!(addr.ip().is_loopback(), "default bind must be 127.0.0.1");

    let st = ControlStatus {
        timecode: "01:12:34:08".into(),
        scene: "12A".into(),
        take: 3,
        ..ControlStatus::default()
    };
    server.update_status(st).expect("update status");

    let (code, body) = send_http(addr, "GET /api/status HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert_eq!(code, 200);
    assert!(body.contains("01:12:34:08"));
    assert!(body.contains("12A"));

    let (code, html) = send_http(addr, "GET /companion HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert_eq!(code, 200);
    assert!(html.contains("Resonate Recorder"));
    assert!(html.contains("UNLOCK MIXER MODE"));

    let t0 = Instant::now();
    let (code, _) = send_http(
        addr,
        "POST /api/record HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\n\r\n{}",
    );
    assert_eq!(code, 200);
    let ev = rx
        .recv_timeout(Duration::from_millis(50))
        .expect("record event within 50ms");
    assert_eq!(ev.action, ControlAction::Record);
    assert!(t0.elapsed() < Duration::from_millis(50));

    // Exercise remaining REST triggers including Q62 SLATE & PL and metadata patch
    for (path, expected) in [
        ("/api/stop", ControlAction::Stop),
        ("/api/circle", ControlAction::MarkCircle),
        ("/api/false-take", ControlAction::MarkFalseTake),
        ("/api/wild-track", ControlAction::MarkWildTrack),
        ("/api/slate", ControlAction::SlateLatchToggle),
        ("/api/private-line", ControlAction::PrivateLineLatchToggle),
    ] {
        let req =
            format!("POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: 2\r\n\r\n{{}}");
        let (code, _) = send_http(addr, &req);
        assert_eq!(code, 200, "endpoint {path} failed");
        let ev = rx.recv_timeout(Duration::from_millis(100)).expect("event");
        assert_eq!(ev.action, expected);
    }

    let meta_body = r#"{"scene":"14B","take":4,"notes":"Clean take"}"#;
    let meta_req = format!(
        "POST /api/metadata HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{meta_body}",
        meta_body.len()
    );
    let (code, _) = send_http(addr, &meta_req);
    assert_eq!(code, 200);
    let ev = rx
        .recv_timeout(Duration::from_millis(100))
        .expect("metadata event");
    assert_eq!(
        ev.action,
        ControlAction::UpdateMetadata(MetadataPatch {
            scene: Some("14B".into()),
            take: Some(4),
            notes: Some("Clean take".into()),
            ..MetadataPatch::default()
        })
    );

    server.shutdown();
}

#[test]
fn lan_pin_security_rotation_and_path_traversal_rejection() {
    let (tx, rx) = unbounded();
    let cfg = HttpServerConfig {
        bind_mode: BindMode::LanOptIn,
        port: 0,
        read_only_companion: true,
        initial_pin: Some("654321".into()),
    };
    let server = HttpControlServer::start(cfg, tx).expect("start LAN HTTP server");
    let connect_addr: SocketAddr = format!("127.0.0.1:{}", server.local_addr().port())
        .parse()
        .expect("loopback target");

    assert!(server.qr_pairing_uri().contains("pin=654321"));

    // Read-only GET /api/status succeeds without PIN
    let (code, _) = send_http(
        connect_addr,
        "GET /api/status HTTP/1.1\r\nHost: lan\r\n\r\n",
    );
    assert_eq!(code, 200);

    // Unauthenticated POST /api/record is blocked in LAN mode (403 Forbidden)
    let (code, _) = send_http(
        connect_addr,
        "POST /api/record HTTP/1.1\r\nHost: lan\r\nContent-Length: 2\r\n\r\n{}",
    );
    assert_eq!(code, 403);

    // Wrong PIN -> 401
    let bad_login = r#"{"pin":"000000"}"#;
    let (code, _) = send_http(
        connect_addr,
        &format!(
            "POST /api/auth/login HTTP/1.1\r\nHost: lan\r\nContent-Length: {}\r\n\r\n{bad_login}",
            bad_login.len()
        ),
    );
    assert_eq!(code, 401);

    // Correct PIN -> Bearer token unlocks Mixer Mode
    let good_login = r#"{"pin":"654321"}"#;
    let (code, body) = send_http(
        connect_addr,
        &format!(
            "POST /api/auth/login HTTP/1.1\r\nHost: lan\r\nContent-Length: {}\r\n\r\n{good_login}",
            good_login.len()
        ),
    );
    assert_eq!(code, 200);
    let parsed: serde_json::Value = serde_json::from_str(&body).expect("login json");
    let token = parsed["token"].as_str().expect("bearer token");

    let auth_rec = format!(
        "POST /api/record HTTP/1.1\r\nHost: lan\r\nAuthorization: Bearer {token}\r\nContent-Length: 2\r\n\r\n{{}}"
    );
    let (code, _) = send_http(connect_addr, &auth_rec);
    assert_eq!(code, 200);
    assert_eq!(
        rx.recv_timeout(Duration::from_millis(100))
            .expect("rec event")
            .action,
        ControlAction::Record
    );

    // Rotating PIN revokes existing session tokens immediately
    let new_pin = server.rotate_pin();
    assert_eq!(new_pin.len(), 6);
    let (code, _) = send_http(connect_addr, &auth_rec);
    assert_eq!(code, 403);

    // Path traversal routes rejected with 400
    for unsafe_path in [
        "/../etc/passwd",
        "/api/%2e%2e/secret",
        "/..\\windows\\win.ini",
    ] {
        let (code, _) = send_http(
            connect_addr,
            &format!("GET {unsafe_path} HTTP/1.1\r\nHost: lan\r\n\r\n"),
        );
        assert_eq!(code, 400, "unsafe route {unsafe_path} must be rejected");
    }

    server.shutdown();
}
