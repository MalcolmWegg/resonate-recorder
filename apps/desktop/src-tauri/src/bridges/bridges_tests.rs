use super::super::osc::target;
use super::*;
use rr_control::{OscArg, OscClient};
use std::net::{SocketAddr, UdpSocket};

fn wait(what: &str, f: impl Fn() -> bool) {
    let began = Instant::now();
    while !f() {
        assert!(began.elapsed() < Duration::from_secs(5), "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A port that is free now.
fn free_port() -> u16 {
    let socket = UdpSocket::bind("127.0.0.1:0").expect("bind");
    socket.local_addr().expect("address").port()
}

#[test]
fn osc_works_both_ways_and_says_when_its_port_is_taken() {
    let engine = Arc::new(Mutex::new(DesktopEngine::new()));
    let panel = UdpSocket::bind("127.0.0.1:0").expect("bind");
    panel
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let mut settings = BridgeSettings::default();
    settings.osc.port = free_port();
    settings.osc.send_to = panel.local_addr().expect("address").to_string();
    let bridges = super::super::Bridges::start(Arc::clone(&engine), settings.clone());
    let health = || bridges.status.lock().expect("status").osc.clone();
    let set = |s: &BridgeSettings| {
        let order = Order::Settings(Box::new(s.clone()));
        assert!(bridges.orders.send(order).is_ok());
    };
    // Off means off: nobody listens on the port.
    let taken = UdpSocket::bind(("127.0.0.1", settings.osc.port)).expect("free");
    settings.osc.on = true;
    set(&settings);
    wait("told that the port is taken", || health().problem.is_some());
    assert!(!health().connected);
    drop(taken);
    settings.osc.network = true;
    set(&settings);
    wait("open", || health().connected && health().problem.is_none());

    let to = SocketAddr::from(([127, 0, 0, 1], settings.osc.port));
    let hand = OscClient::new(to).expect("client");
    let send = |address: &str, arg| {
        let message = rr_control::OscMessage::new(address, vec![arg]);
        assert!(hand.send_message(&message).is_ok());
    };
    send("/resonate/scene", OscArg::String("77C".into()));
    for db in [-30.0, -20.0, -12.0] {
        send("/resonate/track/3/gain", OscArg::Float(db));
    }
    send("/resonate/track/99/gain", OscArg::Float(0.0));
    let fader = || {
        let g = engine.lock().expect("engine");
        g.audio_out.snapshot().track_sends[2].fader_db
    };
    wait("the scene", || {
        engine.lock().expect("engine").state.scene == "77C"
    });
    wait("the fader", || fader() == -12.0);
    assert!(health().heard.is_some());
    // The panel is told the new scene.
    let mut buf = [0; 512];
    loop {
        let n = panel.recv(&mut buf).expect("the scene for the panel");
        let all = rr_control::decode_osc_packet(&buf[..n]).expect("OSC");
        if all[0].args == [OscArg::String("77C".into())] {
            break;
        }
    }
    bridges.end();
    assert!(
        UdpSocket::bind(("0.0.0.0", settings.osc.port)).is_ok(),
        "still open"
    );
}

#[test]
fn a_fault_costs_one_key_and_not_all_remote_controls() {
    let engine = Arc::new(Mutex::new(DesktopEngine::new()));
    let mut settings = BridgeSettings::default();
    settings.osc.on = true;
    settings.osc.port = free_port();
    let bridges = super::super::Bridges::start(Arc::clone(&engine), settings.clone());
    let health = || bridges.status.lock().expect("status").osc.clone();
    wait("open", || health().connected);
    assert!(bridges.orders.send(Order::Fail).is_ok());
    wait("told on the screen", || {
        !engine.lock().expect("engine").state.banners.is_empty()
    });
    // Somebody else fails with the engine in his hands, and a key comes right then.
    let other = Arc::clone(&engine);
    let failed = std::thread::spawn(move || {
        let _held = other.lock();
        std::panic::resume_unwind(Box::new("a fault"));
    });
    assert!(failed.join().is_err() && engine.is_poisoned());
    let to = SocketAddr::from(([127, 0, 0, 1], settings.osc.port));
    let scene = rr_control::OscMessage::new("/resonate/scene", vec![OscArg::String("5".into())]);
    let hand = OscClient::new(to).expect("client");
    assert!(hand.send_message(&scene).is_ok());
    wait("the scene", || lock(&engine).state.scene == "5");
    bridges.end();

    // The connection to a device starts again by itself, and says why.
    assert!(super::super::or_failed(|| panic!("nonsense came in")).is_err());
}

#[test]
fn a_wrong_address_is_told_and_a_right_one_is_found() {
    assert_eq!(target("  "), Ok(None));
    assert!(target("192.168.1.20").is_err());
    let to = SocketAddr::from(([192, 168, 1, 20], 9001));
    assert_eq!(target(" 192.168.1.20:9001 "), Ok(Some(to)));
}
