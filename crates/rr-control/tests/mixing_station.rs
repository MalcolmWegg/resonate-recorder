//! Messages as Mixing Station 3.3.1 sends them (Avantis, offline mode).

use rr_control::{ConsoleChannel, MixingStation};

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
    assert_eq!(questions.len(), 4);
    assert!(
        questions[2].contains(r#""path":"ch.*.cfg.name""#),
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
    };
    assert_eq!(channels[&1], anna);
    assert_eq!(channels[&2], ConsoleChannel::default(), "black, no name");
    assert_eq!(channels[&96].name, "LAST");
    assert!(!channels.contains_key(&97), "an effect is no input");
    assert_eq!(m.model(), Some("Avantis"));

    // The channel is gone, then the console.
    m.take(&value("ch.0.cfg.name", "null"));
    assert_eq!(m.channels()[&1].name, "");
    m.take(&state("connecting"));
    assert!(m.channels().is_empty() && m.model().is_none());
    assert_eq!(m.take(&state("connected")).len(), 4, "asked again");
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
    let mut m = MixingStation::with_key(Some(8));
    assert!(m.switch(true).is_none(), "no console");
    let questions = m.take(&state("connected"));
    assert_eq!(questions.len(), 6);
    assert!(questions[4].contains(r#""path":"ch.*.grp.mute.7""#));
    assert!(questions[5].contains(r#""path":"mutegrp.7.mute""#));

    assert_eq!(m.key_heard(), None);
    m.take(&value("mutegrp.7.mute", "true"));
    assert_eq!((m.key_heard(), m.key_heard()), (Some(true), None));
    assert_eq!(m.light(), Some(true));
    m.take(&value("mutegrp.6.mute", "true"));
    assert_eq!(m.key_heard(), None, "another group");

    let message = m.switch(false).expect("empty");
    assert!(message.contains(r#""path":"/console/data/set/mutegrp.7.mute/val""#));
    assert!(message.contains(r#""method":"POST""#) && message.contains("false"));
    m.take(&value("ch.4.grp.mute.6", "true"));
    m.take(&value("ch.4.grp.mute.7", "false"));
    assert_eq!(m.in_group(), 0);
    m.take(&value("ch.4.grp.mute.7", "true"));
    assert_eq!(m.in_group(), 1);
    assert!(m.switch(true).is_none(), "it would mute that channel");
    m.take(&value("ch.4.grp.mute.7", "false"));
    assert!(m.switch(true).is_some());

    // Another console: nothing is known of its group.
    m.take(&state("idle"));
    assert_eq!(m.light(), None);
    assert_eq!(m.take(&state("connected")).len(), 6);
}
