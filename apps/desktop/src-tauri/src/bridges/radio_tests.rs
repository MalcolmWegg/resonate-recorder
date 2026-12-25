use super::*;
use std::net::TcpListener;

fn strip(name: &str, armed: bool) -> StripState {
    StripState {
        name: name.into(),
        armed,
        ..StripState::default()
    }
}

fn radio(track: usize, linked: bool, percent: Option<u8>) -> TrackRadio {
    let channel = RadioChannel {
        linked: Some(linked),
        battery_percent: percent,
        ..RadioChannel::default()
    };
    TrackRadio {
        track,
        battery_low: channel.battery_low(),
        channel,
    }
}

#[test]
fn only_what_matters_is_told() {
    let mut a = Alerts::default();
    let strips = [strip("Anna", true), strip("Ben", false)];
    // Never switched on, and one on a track that does not record.
    for _ in 0..9 {
        let off = [radio(0, false, None), radio(1, true, Some(3))];
        assert!(a.of(&off, &strips).is_empty());
    }
    let low = [radio(0, true, Some(14))];
    assert_eq!(a.of(&low, &strips), ["Anna BATTERY 14 %"]);
    let off = [radio(0, false, None)];
    assert!(a.of(&off, &strips).is_empty(), "a moment is no drop-out");
    a.of(&off, &strips);
    assert_eq!(a.of(&off, &strips), ["Anna NO SIGNAL"]);
    assert!(a.of(&[radio(0, true, Some(90))], &strips).is_empty());
}

fn wait(what: &str, f: impl Fn() -> bool) {
    let began = Instant::now();
    while !f() {
        assert!(began.elapsed() < Duration::from_secs(12), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A receiver as in Shure's document: it answers `GET 0 ALL`, and sends levels when asked to.
#[test]
fn a_receiver_is_asked_heard_and_missed() {
    let server = TcpListener::bind("127.0.0.1:0").expect("bind");
    let at = server.local_addr().expect("address");
    let receiver = std::thread::spawn(move || {
        let (mut wire, _) = server.accept().expect("a caller");
        let (mut buf, mut heard) = ([0; 256], String::new());
        while !heard.contains("< GET 0 ALL >") {
            let n = wire.read(&mut buf).expect("the question");
            heard.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        let all = "< REP 1 CHAN_NAME {Anna    } >< REP 1 BATT_CHARGE 080 >";
        wire.write_all(all.as_bytes()).expect("the answer");
        while !heard.contains("< SET 1 METER_RATE 01000 >") {
            let n = wire.read(&mut buf).expect("the second question");
            heard.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        let level = "< SAMPLE 1 ALL AB 070 020 >";
        wire.write_all(level.as_bytes()).expect("the level");
        std::thread::sleep(Duration::from_millis(1500));
        // Here its plug is pulled.
    });
    let engine = Mutex::new(DesktopEngine::new());
    let mut r = Radio::default();
    r.set_up(&RadioSettings {
        on: true,
        receivers: vec![ReceiverSettings {
            address: at.to_string(),
            tracks: vec![Some(3)],
            ..ReceiverSettings::default()
        }],
    });
    let level = || r.status()[0].channels.get(&1).and_then(|c| c.rf_dbm);
    wait("the level", || level() == Some(-58.0));
    let strips = vec![strip("x", true); 8];
    assert!(r.look(&engine, &strips));
    assert_eq!((r.tracks()[0].track, r.tracks()[0].battery_low), (3, false));
    receiver.join().expect("the receiver");
    wait("told that it is gone", || !r.status()[0].health.connected);
    r.looked = None;
    r.look(&engine, &strips);
    assert!(r.tracks().is_empty(), "an old level is still shown");
    let banners = &engine.lock().expect("engine").state.banners;
    assert!(banners.iter().any(|b| b.code == BANNER));
}
