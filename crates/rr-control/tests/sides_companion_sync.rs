use std::io::{Read, Write};
use std::net::TcpStream;

use crossbeam_channel::unbounded;
use rr_control::{
    BindMode, CompanionSidesLine, CompanionSidesSync, HttpControlServer, HttpServerConfig,
};

fn http_req(addr: std::net::SocketAddr, req: &str) -> String {
    let mut s = TcpStream::connect(addr).unwrap();
    s.write_all(req.as_bytes()).unwrap();
    s.flush().unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).unwrap();
    buf
}

#[test]
fn boom_op_lan_sides_get_and_pin_cue_sync() {
    let (tx, _rx) = unbounded();
    let server = HttpControlServer::start(
        HttpServerConfig {
            bind_mode: BindMode::LocalhostOnly,
            port: 0,
            read_only_companion: true,
            initial_pin: Some("123456".into()),
        },
        tx,
    )
    .unwrap();
    let addr = server.local_addr();

    server
        .update_sides(CompanionSidesSync {
            scene_number: "42A".into(),
            heading: "INT. WAREHOUSE - NIGHT".into(),
            revision_color: "blue".into(),
            active_element_id: Some("el-0001".into()),
            next_speaker_label: Some("NEXT: CH 06 SARAH".into()),
            lines: vec![CompanionSidesLine {
                id: "el-0001".into(),
                kind: "dialogue".into(),
                character: Some("ALEX".into()),
                channel_pill: Some("CH 05".into()),
                color_hex: Some("#00C853".into()),
                parenthetical: None,
                text: "Keep the generator quiet.".into(),
                secondary_character: None,
                secondary_channel_pill: None,
                secondary_color_hex: None,
                secondary_parenthetical: None,
                secondary_text: None,
                revised: true,
            }],
            cues: Vec::new(),
        })
        .unwrap();

    // 1. Companion HTML includes Boom Op Sides section.
    let html = http_req(addr, "GET /companion HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(html.contains("200 OK"));
    assert!(html.contains("PIN A CUE"));

    // 2. GET /api/sides returns active scene, color-coded lines, and NEXT speaker hint.
    let sides_resp = http_req(addr, "GET /api/sides HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(sides_resp.contains("200 OK"));
    assert!(sides_resp.contains("INT. WAREHOUSE - NIGHT"));
    assert!(sides_resp.contains("NEXT: CH 06 SARAH"));

    // 3. POST /api/sides/cues pins a Q52 Boom Cue and persists on server snapshot.
    let body = r#"{"scene_number":"42A","element_id":"el-0001","text":"Cue Boom 2 — door slam headroom","author":"Boom Op"}"#;
    let post = format!(
        "POST /api/sides/cues HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    let post_resp = http_req(addr, &post);
    assert!(post_resp.contains("200 OK"));
    assert!(post_resp.contains("Cue Boom 2"));

    let cur = server.current_sides();
    assert_eq!(cur.cues.len(), 1);
    assert_eq!(cur.cues[0].author, "Boom Op");
    server.shutdown();
}
