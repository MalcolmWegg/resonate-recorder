use super::*;
use rr_control::{compute_ws_accept_key, read_ws_frame, write_ws_server_frame, WsFrame};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};

fn channels(names: &[(usize, &str)]) -> ConsoleStatus {
    let channel = |(n, name): &(usize, &str)| {
        let channel = ConsoleChannel {
            name: (*name).to_owned(),
            color: Some("#FF1744"),
            ..ConsoleChannel::default()
        };
        (*n, channel)
    };
    ConsoleStatus {
        channels: Arc::new(names.iter().map(channel).collect()),
        ..ConsoleStatus::default()
    }
}

fn console(first: usize) -> Console {
    let settings = ConsoleSettings {
        first,
        ..ConsoleSettings::default()
    };
    Console {
        settings,
        ..Console::default()
    }
}

#[test]
fn a_typed_name_stays_and_a_filled_one_follows() {
    // Tracks 1 and 2 are the mix, 3 is BOOM 1 on input 3.
    let mut tracks = build_default_tracks(16);
    tracks[3].name = "Ben Boom".into();
    tracks[4].input_source = None;
    let mut c = console(1);
    let heard = channels(&[(1, "KICK"), (3, "ANNA"), (4, "CARL"), (5, "DORA"), (6, "")]);
    assert_eq!(c.new_names(&tracks, &heard, false), [(2, "ANNA".into())]);
    assert_eq!(
        c.new_names(&tracks, &heard, true),
        [(2, "ANNA".into()), (3, "CARL".into())]
    );
    tracks[2].name = "ANNA".into();
    c.filled.insert(2, "ANNA".into());
    assert!(c.new_names(&tracks, &heard, false).is_empty());
    let red = TrackColor {
        track: 2,
        color: "#FF1744",
    };
    assert_eq!(
        c.colors_of(&tracks, &heard),
        [red],
        "a typed name keeps its colour"
    );
    // Another name on the console, then one typed here.
    let heard = channels(&[(3, "EMMA")]);
    assert_eq!(c.new_names(&tracks, &heard, false), [(2, "EMMA".into())]);
    tracks[2].name = "Anna K".into();
    assert!(c.new_names(&tracks, &heard, false).is_empty());
    // Input 1 is channel 33 of the console.
    let tracks = build_default_tracks(16);
    let names = console(33).new_names(&tracks, &channels(&[(35, "FAY")]), false);
    assert_eq!(names, [(2, "FAY".into())]);
}

fn wait(what: &str, f: impl Fn() -> bool) {
    let began = Instant::now();
    while !f() {
        assert!(began.elapsed() < Duration::from_secs(12), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn greeted(server: &TcpListener) -> (BufReader<TcpStream>, TcpStream) {
    let (wire, _) = server.accept().expect("a caller");
    let (mut read, mut wire) = (BufReader::new(wire.try_clone().expect("clone")), wire);
    let mut key = String::new();
    loop {
        let mut line = String::new();
        read.read_line(&mut line).expect("the greeting");
        if let Some(k) = line.strip_prefix("Sec-WebSocket-Key: ") {
            key = compute_ws_accept_key(k);
        }
        if line == "\r\n" {
            break;
        }
    }
    let hello = format!("HTTP/1.1 101 Switching Protocols\r\nSec-WebSocket-Accept: {key}\r\n\r\n");
    wire.write_all(hello.as_bytes()).expect("hello");
    (read, wire)
}

/// Mixing Station as it answers, with one name.
fn station(server: &TcpListener) {
    let (mut read, mut wire) = greeted(server);
    let mut asked = 0;
    while asked < 10 {
        if matches!(read_ws_frame(&mut read), Ok(WsFrame::Text(_))) {
            asked += 1;
        }
        if asked == 1 {
            say(&mut wire, "/app/state", r#"{"topState":"connected"}"#);
        }
    }
    let layout =
        r#"{"channelColors":[{"name":"Red"}],"channelTypes":[{"type":0,"offset":0,"count":96}]}"#;
    say(&mut wire, "/console/information", layout);
    say(
        &mut wire,
        "/console/data/get/ch.2.cfg.name",
        r#"{"value":"ANNA"}"#,
    );
    say(
        &mut wire,
        "/console/data/get/ch.2.cfg.color",
        r#"{"value":0}"#,
    );
    std::thread::sleep(Duration::from_millis(1500));
    // Here Mixing Station is closed.
}

fn say(wire: &mut TcpStream, path: &str, body: &str) {
    let text = format!(r#"{{"path":"{path}","method":"GET","body":{body}}}"#);
    write_ws_server_frame(wire, &WsFrame::Text(text)).expect("sent");
}

#[test]
fn a_name_on_the_console_comes_to_its_track_and_stays() {
    let server = TcpListener::bind("127.0.0.1:0").expect("bind");
    let at = server.local_addr().expect("address").to_string();
    let other_side = std::thread::spawn(move || station(&server));
    let engine = Mutex::new(DesktopEngine::new());
    let mut c = Console::default();
    let settings = ConsoleSettings {
        on: true,
        address: at,
        ..ConsoleSettings::default()
    };
    c.set_up(&settings, crossbeam_channel::unbounded().0);
    wait("the colour", || {
        let heard = c.status().channels;
        heard.get(&3).is_some_and(|c| c.color.is_some())
    });
    assert!(c.look(&engine) && !c.look(&engine), "once a second");
    let name = || engine.lock().expect("engine").state.tracks[2].name.clone();
    assert_eq!(name(), "ANNA");
    assert_eq!(c.colors().len(), 1);
    other_side.join().expect("the other side");
    wait("told that it is gone", || !c.status().health.connected);
    assert!(c.status().health.problem.is_some());
    c.take_all(&engine);
    assert_eq!(name(), "ANNA", "names stay when Mixing Station is closed");
}

fn rolls(c: &Console, on: bool) {
    c.lights.rolling.store(on, Ordering::SeqCst);
}

fn problem(c: &Console) -> Option<String> {
    c.status().keys.first()?.problem.clone()
}

fn ready(c: &Console) -> bool {
    let status = c.status();
    status.health.connected && status.keys.iter().any(|k| k.problem.is_none())
}

/// Mixing Station with mute group 8 as the REC key.
struct Desk {
    wire: TcpStream,
    asked: crossbeam_channel::Receiver<String>,
}

impl Desk {
    fn new(server: &TcpListener) -> Self {
        let (mut read, wire) = greeted(server);
        let (to, asked) = crossbeam_channel::unbounded();
        std::thread::spawn(move || {
            while let Ok(frame) = read_ws_frame(&mut read) {
                if let WsFrame::Text(t) = frame {
                    let _ = to.send(t);
                }
            }
        });
        let mut desk = Self { wire, asked };
        say(&mut desk.wire, "/app/state", r#"{"topState":"connected"}"#);
        desk.light(false);
        desk
    }

    fn light(&mut self, on: bool) {
        let body = format!(r#"{{"value":{on}}}"#);
        say(&mut self.wire, "/console/data/get/mutegrp.7.mute", &body);
    }

    fn member(&mut self, on: bool) {
        let body = format!(r#"{{"value":{on}}}"#);
        say(&mut self.wire, "/console/data/get/ch.3.grp.mute.7", &body);
    }

    /// The recorder switches the light, and the console says so.
    fn is_switched(&mut self, secs: u64) -> Option<bool> {
        let end = Instant::now() + Duration::from_secs(secs);
        while let Ok(t) = self.asked.recv_deadline(end) {
            if t.contains("/console/data/set/") {
                assert!(t.contains("mutegrp.7.mute"), "only this one: {t}");
                let on = t.contains("true");
                self.light(on);
                return Some(on);
            }
        }
        None
    }
}

#[test]
fn a_key_on_the_console_rolls_and_its_light_follows() {
    let server = TcpListener::bind("127.0.0.1:0").expect("bind");
    let settings = ConsoleSettings {
        on: true,
        address: server.local_addr().expect("address").to_string(),
        rec_group: 8,
        ..ConsoleSettings::default()
    };
    let (rec, told) = crossbeam_channel::unbounded();
    let mut c = Console::default();
    c.set_up(&settings, rec);
    let mut desk = Desk::new(&server);
    wait("the key", || ready(&c));
    std::thread::sleep(Duration::from_millis(2100));
    let soon = Duration::from_secs(1);

    desk.light(true);
    assert_eq!(told.recv_timeout(soon), Ok(ControlAction::Record));
    rolls(&c, true);
    assert_eq!(desk.is_switched(1), None, "it is right already");
    // A bump, then two presses.
    desk.light(false);
    assert_eq!(desk.is_switched(1), Some(true));
    assert!(told.recv_timeout(soon).is_err(), "one press stops nothing");
    desk.light(false);
    assert_eq!(desk.is_switched(1), Some(true));
    desk.light(false);
    assert_eq!(told.recv_timeout(soon), Ok(ControlAction::Stop));
    rolls(&c, false);
    assert_eq!(desk.is_switched(1), None);
    // REC on the computer.
    rolls(&c, true);
    assert_eq!(desk.is_switched(1), Some(true));
    // A channel in the group: hands off.
    desk.member(true);
    wait("the reason", || problem(&c).is_some());
    rolls(&c, false);
    desk.light(false);
    desk.light(true);
    assert_eq!(desk.is_switched(2), None);
    assert!(told.try_recv().is_err());
    // Taken out: the light is put right, and the key works again.
    desk.member(false);
    assert_eq!(desk.is_switched(4), Some(false));
    wait("ready again", || ready(&c));
    desk.light(true);
    assert_eq!(told.recv_timeout(soon), Ok(ControlAction::Record));
    // Gone in a take: nobody stops it.
    rolls(&c, true);
    let _ = desk.wire.shutdown(std::net::Shutdown::Both);
    wait("told that it is gone", || !c.status().health.connected);
    assert!(told.try_recv().is_err());
}

/// Tracks 3 and 4 (inputs 3 and 4) are outputs 11 and 12 of port 3: channels 20 and 21.
#[test]
fn the_patch_of_the_console_says_which_channel_comes_in_where() {
    let mut c = console(1);
    c.settings.port = Some(3);
    c.settings.first_output = 9;
    let mut heard = channels(&[(3, "NOT ME"), (20, "ANNA"), (21, "BEN"), (22, "")]);
    let mut outputs = vec![None; 16];
    outputs[10..14].copy_from_slice(&[Some(20), Some(21), Some(22), Some(99)]);
    heard.outputs = Arc::new(outputs);
    let tracks = build_default_tracks(16);
    let names = c.new_names(&tracks, &heard, false);
    assert_eq!(names, [(2, "ANNA".into()), (3, "BEN".into())]);
    let patch = c.patch_of(&tracks, &heard);
    let line = |input: usize| patch.iter().find(|l| l.input == input).expect("a line");
    assert_eq!((line(3).channel, line(3).name.as_str()), (Some(20), "ANNA"));
    assert_eq!(line(5).channel, Some(22));
    assert_eq!(line(6).channel, None, "a channel the console does not have");
    c.settings.colors = false;
    assert!(c.colors_of(&tracks, &heard).is_empty());
}

#[test]
fn a_mute_group_is_only_one_key() {
    let mut s = ConsoleSettings {
        rec_group: 8,
        circle_group: 8,
        wild_group: 7,
        ..ConsoleSettings::default()
    };
    assert_eq!(s.keys(), [(KeyKind::Rec, 8), (KeyKind::Wild, 7)]);
    s.rec_group = 0;
    assert_eq!(s.wants().groups, [8, 7]);
    // Settings from before there was all this.
    let old = r#"{"on":true,"address":"10.0.0.5","first":33,"recGroup":8}"#;
    let old: ConsoleSettings = serde_json::from_str(old).expect("old settings");
    assert!(old.names && old.colors && old.port.is_none() && !old.follow_solo);
    assert_eq!((old.first, old.rec_group), (33, 8));
}

/// All that a console tells while somebody works at it.
#[test]
fn listening_talkback_and_changes_reach_the_recorder() {
    let server = TcpListener::bind("127.0.0.1:0").expect("bind");
    let settings = ConsoleSettings {
        on: true,
        address: server.local_addr().expect("address").to_string(),
        follow_solo: true,
        talk_slate: true,
        ..ConsoleSettings::default()
    };
    let mut eng = DesktopEngine::new();
    let folder = std::env::temp_dir().join(format!("rr-console-{}", std::process::id()));
    eng.set_storage_paths(folder.display().to_string(), None)
        .expect("a folder");
    eng.allow_offline_record = true;
    let engine = Mutex::new(eng);
    let (act, told) = crossbeam_channel::unbounded();
    let mut c = Console::default();
    c.set_up(&settings, act.clone());
    let mut desk = Desk::new(&server);
    let mut now = |path: &str, value: &str| {
        let path = format!("/console/data/get/{path}");
        say(&mut desk.wire, &path, &format!(r#"{{"value":{value}}}"#));
    };
    let layout = r#"{"channelTypes":[{"type":0,"offset":0,"count":96}]}"#;
    now("ch.2.cfg.name", "\"ANNA\"");
    now("ch.2.headamp.gain", "30");
    now("tb.ch.0.talk", "false");
    say(&mut desk.wire, "/console/information", layout);
    let c = std::cell::RefCell::new(c);
    let turn = |what: &str, f: &dyn Fn(&DesktopEngine) -> bool| {
        wait(what, || {
            c.borrow_mut().follow(&engine);
            c.borrow_mut().look(&engine);
            f(&engine.lock().expect("engine"))
        });
    };
    turn("the name", &|g| g.state.tracks[2].name == "ANNA");
    // Listened to on the console; what is pressed here stays.
    engine.lock().expect("engine").state.tracks[5].pfl = true;
    let mut now = |path: &str, value: &str| {
        let path = format!("/console/data/get/{path}");
        say(&mut desk.wire, &path, &format!(r#"{{"value":{value}}}"#));
    };
    now("ch.2.solo", "true");
    turn("PFL", &|g| g.state.tracks[2].pfl);
    now("ch.2.solo", "false");
    turn("PFL off", &|g| !g.state.tracks[2].pfl);
    assert!(engine.lock().expect("engine").state.tracks[5].pfl);
    let slate = |active| Ok(ControlAction::SlatePtt { active });
    now("tb.ch.0.talk", "true");
    turn("SLATE", &|_| !told.is_empty());
    assert_eq!(told.try_recv(), slate(true));
    // A gain is turned while it rolls.
    engine.lock().expect("engine").start_record().expect("REC");
    now("ch.2.headamp.gain", "36.5");
    wait("the gain", || {
        let gain = c.borrow().status().channels[&3].input.gain;
        gain == Some(365)
    });
    c.borrow_mut().follow(&engine);
    engine.lock().expect("engine").stop_record().expect("STOP");
    let notes = engine.lock().expect("engine").state.takes[0].notes.clone();
    assert!(
        notes.contains("CONSOLE: ANNA GAIN 30 > 36.5 dB AT 0:0"),
        "{notes}"
    );
    // Gone, or switched off: nothing stays open.
    now("ch.2.solo", "true");
    turn("PFL", &|g| g.state.tracks[2].pfl);
    assert!(told.is_empty(), "SLATE is still held");
    c.borrow_mut().set_up(&ConsoleSettings::default(), act);
    c.borrow_mut().follow(&engine);
    assert_eq!(told.try_recv(), slate(false));
    assert!(!engine.lock().expect("engine").state.tracks[2].pfl);
    let _ = std::fs::remove_dir_all(folder);
}
