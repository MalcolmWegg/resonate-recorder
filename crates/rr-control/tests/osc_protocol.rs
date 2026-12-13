use std::net::UdpSocket;
use std::time::Duration;

use crossbeam_channel::unbounded;
use rr_control::{
    decode_osc_packet, encode_osc_message, BindMode, ControlAction, ControlStatus, MetadataPatch,
    OscArg, OscClient, OscControlServer, OscMessage,
};

#[test]
fn osc_codec_roundtrip_and_live_udp_server_client() {
    let (tx, rx) = unbounded();
    let server = OscControlServer::start(BindMode::LocalhostOnly, 0, tx).expect("start OSC");
    assert!(server.local_addr().ip().is_loopback());

    let client = OscClient::new(server.local_addr()).expect("OSC client");
    client
        .send_message(&OscMessage::new("/resonate/record", vec![]))
        .expect("send record");
    client
        .send_message(&OscMessage::new(
            "/resonate/scene",
            vec![OscArg::String("24B".into())],
        ))
        .expect("send scene");
    client
        .send_message(&OscMessage::new("/resonate/take", vec![OscArg::Int(5)]))
        .expect("send take");
    client
        .send_message(&OscMessage::new("/resonate/pl", vec![OscArg::Bool(true)]))
        .expect("send pl");
    client
        .send_message(&OscMessage::new(
            "/resonate/track/3/solo",
            vec![OscArg::Int(1)],
        ))
        .expect("send solo");
    client
        .send_message(&OscMessage::new("/resonate/stop", vec![]))
        .expect("send stop");

    let expected = [
        ControlAction::Record,
        ControlAction::UpdateMetadata(MetadataPatch {
            scene: Some("24B".into()),
            ..MetadataPatch::default()
        }),
        ControlAction::UpdateMetadata(MetadataPatch {
            take: Some(5),
            ..MetadataPatch::default()
        }),
        ControlAction::PrivateLinePtt { active: true },
        ControlAction::SetTrackSolo {
            track: 2,
            solo: true,
        },
        ControlAction::Stop,
    ];
    for exp in expected {
        let ev = rx
            .recv_timeout(Duration::from_millis(200))
            .expect("OSC event");
        assert_eq!(ev.action, exp);
    }

    // Outbound OSC status broadcast verification
    let sink = UdpSocket::bind("127.0.0.1:0").expect("bind sink");
    sink.set_read_timeout(Some(Duration::from_millis(200)))
        .expect("timeout");
    let broadcaster = OscClient::new(sink.local_addr().expect("addr")).expect("broadcaster");
    let status = ControlStatus {
        timecode: "03:00:10:04".into(),
        meter_peaks_dbfs: vec![-18.5, -20.0],
        ..ControlStatus::default()
    };
    let sent = broadcaster.send_status(&status).expect("send status");
    assert_eq!(sent, 7); // 5 status messages + 2 meters

    let mut received_addrs = Vec::new();
    let mut buf = [0u8; 512];
    for _ in 0..sent {
        let (n, _) = sink.recv_from(&mut buf).expect("recv status packet");
        let msgs = decode_osc_packet(&buf[..n]).expect("decode OSC");
        received_addrs.push(msgs[0].address.clone());
    }
    assert!(received_addrs.contains(&"/resonate/status/tc".to_owned()));
    assert!(received_addrs.contains(&"/resonate/meter/1".to_owned()));
    assert!(received_addrs.contains(&"/resonate/meter/2".to_owned()));

    // Verify #bundle decoding
    let m1 = encode_osc_message(&OscMessage::new("/resonate/record", vec![])).expect("enc1");
    let m2 = encode_osc_message(&OscMessage::new("/resonate/circle", vec![])).expect("enc2");
    let mut bundle = b"#bundle\0\0\0\0\0\0\0\0\x01".to_vec();
    bundle.extend_from_slice(&(m1.len() as u32).to_be_bytes());
    bundle.extend_from_slice(&m1);
    bundle.extend_from_slice(&(m2.len() as u32).to_be_bytes());
    bundle.extend_from_slice(&m2);
    let decoded = decode_osc_packet(&bundle).expect("decode bundle");
    assert_eq!(decoded.len(), 2);

    server.shutdown();
}
