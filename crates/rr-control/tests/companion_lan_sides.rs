//! LAN companion as the iPad sees it: no read-only monitor, so everything needs the PIN.
//! Loopback is not trusted in `LanOptIn`, so 127.0.0.1 behaves like a tablet on the Wi-Fi.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use crossbeam_channel::unbounded;
use rr_control::{
    read_ws_frame, BindMode, CompanionSidesLine, CompanionSidesSync, HttpControlServer,
    HttpServerConfig, WsFrame,
};

fn lan_server() -> (HttpControlServer, SocketAddr) {
    let (tx, _rx) = unbounded();
    let server = HttpControlServer::start(
        HttpServerConfig {
            bind_mode: BindMode::LanOptIn,
            port: 0,
            read_only_companion: false,
            initial_pin: Some("246810".into()),
        },
        tx,
    )
    .unwrap();
    let addr = SocketAddr::from(([127, 0, 0, 1], server.local_addr().port()));
    (server, addr)
}

fn http(addr: SocketAddr, req: &str) -> String {
    let mut s = TcpStream::connect(addr).unwrap();
    s.write_all(req.as_bytes()).unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).unwrap();
    buf
}

fn post(addr: SocketAddr, path: &str, token: Option<&str>, body: &str) -> String {
    let auth = token
        .map(|t| format!("Authorization: Bearer {t}\r\n"))
        .unwrap_or_default();
    http(
        addr,
        &format!(
            "POST {path} HTTP/1.1\r\nHost: cart\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    )
}

fn login(addr: SocketAddr) -> String {
    let resp = post(addr, "/api/auth/login", None, r#"{"pin":"246810"}"#);
    let body = resp.split("\r\n\r\n").nth(1).unwrap();
    let v: serde_json::Value = serde_json::from_str(body).unwrap();
    v["token"].as_str().unwrap().to_owned()
}

fn line(id: &str, character: &str, text: &str) -> CompanionSidesLine {
    CompanionSidesLine {
        id: id.into(),
        kind: "dialogue".into(),
        character: Some(character.into()),
        channel_pill: Some("CH 02".into()),
        color_hex: Some("#2E7D32".into()),
        parenthetical: None,
        text: text.into(),
        secondary_character: None,
        secondary_channel_pill: None,
        secondary_color_hex: None,
        secondary_parenthetical: None,
        secondary_text: None,
        revised: false,
    }
}

/// Upgrade to `/ws`, offering `protocols`. Returns the status line, headers and reader.
fn ws_upgrade(addr: SocketAddr, protocols: Option<&str>) -> (String, String, BufReader<TcpStream>) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let proto = protocols
        .map(|p| format!("Sec-WebSocket-Protocol: {p}\r\n"))
        .unwrap_or_default();
    let req = format!(
        "GET /ws HTTP/1.1\r\nHost: cart\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n{proto}\r\n"
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut reader = BufReader::new(s);
    let mut status = String::new();
    reader.read_line(&mut status).unwrap();
    let mut headers = String::new();
    loop {
        let mut l = String::new();
        if reader.read_line(&mut l).unwrap_or(0) == 0 || l == "\r\n" {
            break;
        }
        headers.push_str(&l);
    }
    (status, headers, reader)
}

#[test]
fn desktop_sides_reach_a_pin_unlocked_tablet_over_websocket() {
    let (server, addr) = lan_server();

    // Without the PIN the tablet sees nothing.
    let (status, _, _) = ws_upgrade(addr, None);
    assert!(status.contains("403"), "{status}");
    let get = http(addr, "GET /api/sides HTTP/1.1\r\nHost: cart\r\n\r\n");
    assert!(get.contains("403"));

    // With the PIN token as a subprotocol the cart accepts and echoes it.
    let token = login(addr);
    let offered = format!("rr-token.{token}");
    let (status, headers, mut reader) = ws_upgrade(addr, Some(&offered));
    assert!(status.contains("101"), "{status}");
    assert!(headers.contains(&format!("Sec-WebSocket-Protocol: {offered}")));
    let WsFrame::Text(first) = read_ws_frame(&mut reader).unwrap() else {
        panic!("expected the status snapshot");
    };
    assert!(first.contains("\"roll\""));

    // The desktop pushes the live scene; the tablet receives it.
    let sides = CompanionSidesSync {
        scene_number: "12".into(),
        heading: "INT. FERRY DECK - NIGHT".into(),
        revision_color: "pink".into(),
        active_element_id: Some("el-0002".into()),
        next_speaker_label: Some("NEXT: CH 02 MARA".into()),
        lines: vec![line("el-0002", "MARA", "Tie it off.")],
        cues: Vec::new(),
    };
    let delivered = server.update_sides(sides.clone()).unwrap();
    assert_eq!(delivered, 1);
    let WsFrame::Text(pushed) = read_ws_frame(&mut reader).unwrap() else {
        panic!("expected sides_sync");
    };
    let v: serde_json::Value = serde_json::from_str(&pushed).unwrap();
    assert_eq!(v["type"], "sides_sync");
    let got: CompanionSidesSync = serde_json::from_value(v["sides"].clone()).unwrap();
    assert_eq!(got, sides);

    // A stale token is refused, and a malformed subprotocol is ignored.
    let (status, _, _) = ws_upgrade(addr, Some("rr-token.not-a-session"));
    assert!(status.contains("403"));
    let (status, _, _) = ws_upgrade(addr, Some("rr-token.<script>"));
    assert!(status.contains("403"));
    server.shutdown();
}

/// A tablet that has been told it is connected is on the list: the very next change reaches it.
#[test]
fn a_tablet_gets_the_first_change_after_connecting() {
    let (server, addr) = lan_server();
    let offered = format!("rr-token.{}", login(addr));
    let mut tablets = Vec::new();
    for i in 1..=20 {
        let (status, _, mut reader) = ws_upgrade(addr, Some(&offered));
        assert!(status.contains("101"), "{status}");
        let delivered = server.update_sides(CompanionSidesSync::default()).unwrap();
        assert_eq!(delivered, i, "tablet {i} missed the change");
        // The status always comes first, then the change.
        let WsFrame::Text(first) = read_ws_frame(&mut reader).unwrap() else {
            panic!("expected the status snapshot");
        };
        assert!(first.contains("\"roll\""));
        let WsFrame::Text(second) = read_ws_frame(&mut reader).unwrap() else {
            panic!("expected sides_sync");
        };
        assert!(second.contains("sides_sync"));
        tablets.push(reader);
    }
    server.shutdown();
}

#[test]
fn tablet_cues_are_validated_before_they_sync() {
    let (server, addr) = lan_server();
    let token = login(addr);
    server
        .update_sides(CompanionSidesSync {
            scene_number: "12".into(),
            lines: vec![line("el-0002", "MARA", "Tie it off.")],
            ..CompanionSidesSync::default()
        })
        .unwrap();

    let no_pin = post(
        addr,
        "/api/sides/cues",
        None,
        r#"{"scene_number":"12","element_id":"el-0002","text":"x"}"#,
    );
    assert!(no_pin.contains("403"));

    let unknown_line = post(
        addr,
        "/api/sides/cues",
        Some(&token),
        r#"{"scene_number":"12","element_id":"el-9999","text":"x"}"#,
    );
    assert!(unknown_line.contains("400"));

    let long = "a".repeat(500);
    let body = format!(
        r#"{{"scene_number":"12","element_id":"el-0002","text":"{long}","color":"red;background:url(x)","author":"  "}}"#
    );
    let ok = post(addr, "/api/sides/cues", Some(&token), &body);
    assert!(ok.contains("200 OK"), "{ok}");
    let cue = &server.current_sides().cues[0];
    assert_eq!(cue.text.chars().count(), 200);
    assert_eq!(cue.color, "#FFB000");
    assert_eq!(cue.author, "Boom Op");
    server.shutdown();
}

#[test]
fn manifest_and_icon_are_served_for_add_to_home_screen() {
    let (server, addr) = lan_server();
    let page = http(addr, "GET / HTTP/1.1\r\nHost: cart\r\n\r\n");
    assert!(page.contains("200 OK"));
    assert!(page.contains(r#"rel="manifest" href="/manifest.webmanifest""#));
    assert!(page.contains("apple-mobile-web-app-capable"));
    let manifest = http(
        addr,
        "GET /manifest.webmanifest HTTP/1.1\r\nHost: cart\r\n\r\n",
    );
    assert!(manifest.contains("application/manifest+json"));
    assert!(manifest.contains("\"standalone\""));
    let mut s = TcpStream::connect(addr).unwrap();
    s.write_all(b"GET /icon-256.png HTTP/1.1\r\nHost: cart\r\n\r\n")
        .unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    assert!(buf.windows(4).any(|w| w == b"\x89PNG"));
    server.shutdown();
}
