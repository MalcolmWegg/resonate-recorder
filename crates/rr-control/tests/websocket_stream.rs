use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::Duration;

use crossbeam_channel::unbounded;
use rr_control::{
    compute_ws_accept_key, read_ws_frame, write_ws_client_frame, BindMode, ControlAction,
    ControlStatus, HttpControlServer, HttpServerConfig, WsFrame,
};

#[test]
fn rfc6455_accept_key_matches_standard_vector() {
    // Official RFC 6455 §1.3 test vector
    assert_eq!(
        compute_ws_accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );
}

/// A tablet whose page is asleep keeps its connection open but takes nothing from it.
#[test]
fn a_sleeping_tablet_does_not_hold_up_the_cart() {
    let (tx, _rx) = unbounded();
    let cfg = HttpServerConfig {
        bind_mode: BindMode::LocalhostOnly,
        port: 0,
        read_only_companion: true,
        initial_pin: None,
    };
    let server = HttpControlServer::start(cfg, tx).expect("start server");
    let addr = server.local_addr();
    let mut asleep = TcpStream::connect(addr).expect("connect");
    let hello = format!(
        "GET /ws HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    asleep.write_all(hello.as_bytes()).expect("upgrade");
    std::thread::sleep(Duration::from_millis(500));

    let (done_tx, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // 64 MB in all: far more than the system keeps for a page that does not read.
        let status = ControlStatus {
            notes: "x".repeat(1 << 20),
            ..ControlStatus::default()
        };
        for _ in 0..64 {
            let _ = server.update_status(status.clone());
        }
        server.shutdown();
        let _ = done_tx.send(());
    });
    assert!(
        done.recv_timeout(Duration::from_secs(20)).is_ok(),
        "the cart waits for the tablet for ever"
    );
    drop(asleep);
}

#[test]
fn live_websocket_status_push_ping_pong_and_command_dispatch() {
    let (tx, rx) = unbounded();
    let cfg = HttpServerConfig {
        bind_mode: BindMode::LocalhostOnly,
        port: 0,
        read_only_companion: true,
        initial_pin: Some("112233".into()),
    };
    let server = HttpControlServer::start(cfg, tx).expect("start server");
    let addr = server.local_addr();

    let mut stream = TcpStream::connect(addr).expect("connect ws");
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("timeout");

    let upgrade_req = format!(
        "GET /ws HTTP/1.1\r\n\
         Host: {addr}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n\r\n"
    );
    stream
        .write_all(upgrade_req.as_bytes())
        .expect("send upgrade");
    stream.flush().expect("flush");

    let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
    let mut status_line = String::new();
    reader.read_line(&mut status_line).expect("read status");
    assert!(status_line.contains("101 Switching Protocols"));

    let mut saw_accept = false;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("read header");
        if line == "\r\n" || line.is_empty() {
            break;
        }
        if line.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo=") {
            saw_accept = true;
        }
    }
    assert!(saw_accept, "missing RFC 6455 Sec-WebSocket-Accept header");

    // 1. Immediate initial status snapshot arrives on connect
    let initial = read_ws_frame(&mut reader).expect("read initial status frame");
    let WsFrame::Text(initial_json) = initial else {
        panic!("expected text frame, got {initial:?}");
    };
    assert!(initial_json.contains("\"roll\":\"S001\""));

    // 2. Live status broadcast push arrives when server updates status
    let next_status = ControlStatus {
        recording: true,
        transport_state: "RECORDING".into(),
        timecode: "02:34:56:12".into(),
        ..ControlStatus::default()
    };
    let delivered = server.update_status(next_status).expect("broadcast");
    assert_eq!(delivered, 1);

    let pushed = read_ws_frame(&mut reader).expect("read pushed frame");
    let WsFrame::Text(pushed_json) = pushed else {
        panic!("expected pushed text frame");
    };
    assert!(pushed_json.contains("02:34:56:12"));
    assert!(pushed_json.contains("\"recording\":true"));

    // 3. Ping -> Pong keepalive
    write_ws_client_frame(&mut stream, &WsFrame::Ping(b"hb".to_vec()), [1, 2, 3, 4])
        .expect("send ping");
    let pong = read_ws_frame(&mut reader).expect("read pong");
    assert_eq!(pong, WsFrame::Pong(b"hb".to_vec()));

    // 4. Masked client JSON command dispatches ControlEvent
    let cmd_json = serde_json::to_string(&ControlAction::MarkCircle).expect("serialize cmd");
    write_ws_client_frame(&mut stream, &WsFrame::Text(cmd_json), [9, 8, 7, 6])
        .expect("send command");
    let ev = rx
        .recv_timeout(Duration::from_millis(200))
        .expect("receive ws command");
    assert_eq!(ev.action, ControlAction::MarkCircle);

    write_ws_client_frame(&mut stream, &WsFrame::Close, [0, 0, 0, 0]).expect("close");
    server.shutdown();
}
