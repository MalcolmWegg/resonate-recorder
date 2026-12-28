//! Messages as Mixing Station 3.3.1 sends them (Avantis, offline mode).

use rr_control::{ConsoleChannel, ConsoleWants, MixingStation};

fn state(top: &str) -> String {
    format!(
        r#"{{"path":"/app/state","method":"GET","body":{{"msg":"","progress":0,"state":"{top}","topState":"{top}"}},"error":null}}"#
    )
}

fn value(path: &str, value: &str) -> String {
    format!(
        r#"{{"path":"/console/data/get/{path}","method":"GET","body":{{"format":"val","value":{value}}}}}"#
    )
}

const LAYOUT: &str = r#"{"path":"/console/information","method":"GET","body":{"totalChannels":168,
"channelColors":[{"name":"Black","styleClass":"mixer-black"},{"name":"Red","styleClass":"mixer-red"},
{"name":"Green","styleClass":"mixer-green"}],"channelTypes":[
{"offset":96,"stereo":true,"name":"FX Return","count":12,"shortName":"FX","type":1},
{"offset":0,"stereo":false,"name":"Input","count":96,"shortName":"Ch","type":0}]},"error":null}"#;

#[test]
fn names_and_colours_of_the_input_channels() {
    let mut m = MixingStation::default();
    assert!(MixingStation::hello().contains("/app/state"));
    assert!(m.take(&state("idle")).is_empty());
    assert!(m.take(&state("connecting")).is_empty());
    assert!(!m.has_console());

    let questions = m.take(&state("connected"));
    assert_eq!(questions.len(), 5);
    assert!(
        questions[3].contains(r#""path":"ch.*.cfg.name""#),
        "{questions:?}"
    );
    assert!(m.take(&state("connected")).is_empty(), "asked twice");

    // Values may come before the layout.
    m.take(&value("ch.0.cfg.name", r#""ANNA ""#));
    m.take(&value("ch.0.cfg.color", "1"));
    m.take(&value("ch.1.cfg.color", "0"));
    m.take(&value("ch.95.cfg.name", r#""LAST""#));
    m.take(&value("ch.96.cfg.name", r#""REVERB""#));
    assert!(m.channels().is_empty());
    m.take(LAYOUT);
    m.take(r#"{"path":"/app/mixers/current","body":{"currentModel":"Avantis"}}"#);

    let channels = m.channels();
    let anna = ConsoleChannel {
        name: "ANNA".into(),
        color: Some("#FF1744"),
        open: true,
        ..ConsoleChannel::default()
    };
    assert_eq!(channels[&1], anna);
    let nobody = &channels[&2];
    assert!(nobody.color.is_none() && nobody.name.is_empty(), "black");
    assert_eq!(channels[&96].name, "LAST");
    assert!(!channels.contains_key(&97), "an effect is no input");
    assert_eq!(m.model(), Some("Avantis"));

    // The channel is gone, then the console.
    m.take(&value("ch.0.cfg.name", "null"));
    assert_eq!(m.channels()[&1].name, "");
    m.take(&state("connecting"));
    assert!(m.channels().is_empty() && m.model().is_none());
    assert_eq!(m.take(&state("connected")).len(), 5, "asked again");
}

#[test]
fn rubbish_and_a_refusal() {
    let mut m = MixingStation::default();
    for bad in [
        "",
        "[]",
        "{}",
        "null",
        r#"{"path":7}"#,
        r#"{"path":"/console/data/get/ch.x.cfg.name"}"#,
    ] {
        assert!(m.take(bad).is_empty());
    }
    let no =
        r#"{"path":"/console/data/subscribe","method":"POST","body":null,"error":"no access"}"#;
    m.take(no);
    assert!(m.refused().is_none(), "without a console it always says no");
    m.take(&state("connected"));
    m.take(no);
    assert_eq!(m.refused(), Some("no access"));
}

#[test]
fn a_mute_group_as_a_key_only_while_nothing_is_in_it() {
    let mut m = MixingStation::new(ConsoleWants {
        groups: vec![8],
        ..ConsoleWants::default()
    });
    assert!(m.switch(8, true).is_none(), "no console");
    let questions = m.take(&state("connected"));
    assert_eq!(questions.len(), 7);
    assert!(questions[5].contains(r#""path":"ch.*.grp.mute.7""#));
    assert!(questions[6].contains(r#""path":"mutegrp.7.mute""#));

    assert_eq!(m.key_heard(), None);
    m.take(&value("mutegrp.7.mute", "true"));
    assert_eq!((m.key_heard(), m.key_heard()), (Some((8, true)), None));
    assert_eq!(m.light(8), Some(true));
    m.take(&value("mutegrp.6.mute", "true"));
    assert_eq!(m.key_heard(), None, "another group");

    let message = m.switch(8, false).expect("empty");
    assert!(message.contains(r#""path":"/console/data/set/mutegrp.7.mute/val""#));
    assert!(message.contains(r#""method":"POST""#) && message.contains("false"));
    m.take(&value("ch.4.grp.mute.6", "true"));
    m.take(&value("ch.4.grp.mute.7", "false"));
    assert_eq!(m.in_group(8), 0);
    m.take(&value("ch.4.grp.mute.7", "true"));
    assert_eq!(m.in_group(8), 1);
    assert!(m.switch(8, true).is_none(), "it would mute that channel");
    m.take(&value("ch.4.grp.mute.7", "false"));
    assert!(m.switch(8, true).is_some());

    // Another console: nothing is known of its group.
    m.take(&state("idle"));
    assert_eq!(m.light(8), None);
    assert_eq!(m.take(&state("connected")).len(), 7);
}

fn body(path: &str, body: &str) -> String {
    format!(r#"{{"path":"{path}","method":"GET","body":{body}}}"#)
}

/// Port 3 gives out: channel 2, the socket of channel 1, a mix, nothing, and channel 1 of a pair.
#[test]
fn the_patch_of_an_output_port() {
    let mut m = MixingStation::new(ConsoleWants {
        port: Some(3),
        ..ConsoleWants::default()
    });
    let questions = m.take(&state("connected")).join("\n");
    for path in [
        "routing.out.3.*",
        "definitions2/routing.out.3.0",
        "ch.*.routing.srcCfg.*",
    ] {
        assert!(questions.contains(path), "{path}");
    }
    m.take(LAYOUT);
    let ports = r#"{"name":"","child":{"3":{"val":["0","1"],"name":"I/O Port 1"},"0":{"val":["0"],"name":"Local Out"}}}"#;
    m.take(&body("/console/data/paths/routing.out", ports));
    let ports: Vec<_> = m
        .ports()
        .iter()
        .map(|p| (p.id, p.name.as_str(), p.outputs))
        .collect();
    assert_eq!(ports, [(0, "Local Out", 1), (3, "I/O Port 1", 2)]);
    let out = r#"{"value":{"enums":[{"name":"None - None","id":0},{"name":"Mix - Mix 1","id":7},
        {"name":"Input - Ch 1","id":26},{"name":"Input - Ch 2","id":27},{"name":"Input - StCh 3","id":28},
        {"name":"Input - StCh 3","id":29},{"name":"SLink - SL 02","id":400}]}}"#;
    m.take(&body("/console/data/definitions2/routing.out.3.0", out));
    let sources = r#"{"value":{"enums":[{"name":"None - None","id":0},{"name":"SLink - SL 01","id":15},{"name":"SLink - SL 02","id":16}]}}"#;
    m.take(&body(
        "/console/data/definitions2/ch.0.routing.srcCfg.0",
        sources,
    ));
    m.take(&value("ch.0.routing.srcCfg.0", "16"));
    m.take(&value("ch.1.routing.srcCfg.0", "16"));
    for (n, id) in [27, 400, 7, 0, 29].iter().enumerate() {
        m.take(&value(&format!("routing.out.3.{n}"), &id.to_string()));
    }
    m.take(&value("routing.out.2.0", "26"));
    assert_eq!(m.outputs(), [Some(2), Some(1), None, None, Some(4)]);
}

#[test]
fn the_preamp_of_a_channel_is_the_one_at_its_socket() {
    let mut m = MixingStation::new(ConsoleWants {
        inputs: true,
        ..ConsoleWants::default()
    });
    m.take(&state("connected"));
    m.take(LAYOUT);
    let sources = r#"{"value":{"enums":[{"name":"None - None","id":0},{"name":"Local Socket - Local 01","id":1},
        {"name":"Local Socket - Local AES 01","id":13},{"name":"SLink - SL 01","id":15}]}}"#;
    m.take(&body(
        "/console/data/definitions2/ch.0.routing.srcCfg.0",
        sources,
    ));
    m.take(&value("ch.0.routing.srcCfg.0", "15"));
    m.take(&value("ch.0.routing.srcCfg.1", "1"));
    m.take(&value("headamp.0.gain", "12.0"));
    m.take(&value("headamp.1.gain", "30.04"));
    m.take(&value("headamp.1.+48v", "true"));
    m.take(&value("ch.0.preamp.trim", "-3.0"));
    m.take(&value("ch.0.preamp.inv", "false"));
    let input = m.channels()[&1].input.clone();
    assert_eq!(input.source.as_deref(), Some("SL 01"));
    assert_eq!((input.gain, input.trim), (Some(300), Some(-30)));
    assert_eq!(
        (input.phantom, input.pad, input.inverted),
        (Some(true), None, Some(false))
    );
    // Source B is chosen, then none.
    m.take(&value("ch.0.cfg.srcSel", "1"));
    assert_eq!(m.channels()[&1].input.gain, Some(120));
    m.take(&value("ch.0.routing.srcCfg.1", "0"));
    assert_eq!(m.channels()[&1].input.gain, None);
    // A console that does not number its preamps.
    m.take(&value("ch.1.headamp.gain", "20"));
    assert_eq!(m.channels()[&2].input.gain, Some(200));
}

#[test]
fn levels_listening_and_talkback() {
    let mut m = MixingStation::new(ConsoleWants {
        levels: true,
        solo: true,
        talkback: true,
        ..ConsoleWants::default()
    });
    m.take(&state("connected"));
    let meters = m.take(LAYOUT).join("");
    assert!(meters.contains("metering2/subscribe") && meters.contains(r#""index":95"#));
    assert!(!meters.contains(r#""index":96"#));
    assert!(m.has_changed() && !m.has_changed());
    m.take(&body(
        "/console/metering2/0",
        r#"{"v":[[-12.5],[-90.0],[]]}"#,
    ));
    assert_eq!(m.levels(), [-12.5, -90.0, f32::NEG_INFINITY]);
    assert!(!m.has_changed(), "levels always come");
    assert_eq!(m.talks(), None);
    m.take(&value("tb.ch.0.talk", "false"));
    assert_eq!(m.talks(), Some(false));
    m.take(&value("tb.ch.1.talk", "true"));
    assert_eq!(m.talks(), Some(true));
    m.take(&value("ch.4.solo", "true"));
    m.take(&value("ch.4.mix.lvl", "-90.0"));
    let five = m.channels()[&5].clone();
    assert!(five.solo && !five.open);
    m.take(&value("ch.4.mix.lvl", "0"));
    assert!(m.channels()[&5].open);
    m.take(&value("ch.4.mix.on", "false"));
    assert!(!m.channels()[&5].open, "muted");
}
