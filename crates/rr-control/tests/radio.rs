//! The examples of the makers' documents.

use rr_control::{EwDx, RadioChannel, Shure};

fn fed(text: &str) -> RadioChannel {
    let mut r = Shure::default();
    r.take(text.as_bytes());
    r.channels.remove(&1).unwrap_or_default()
}

#[test]
fn axient() {
    let c = fed("< REP 1 CHAN_NAME {Lead <Vox>                      } >\
        < REP 1 FREQUENCY 0578350 >< REP 1 TX_BATT_CHARGE_PERCENT 088 >\
        < REP 1 TX_BATT_BARS 004 >< REP 1 TX_BATT_MINS 00125 >< REP 1 TX_MUTE_MODE_STATUS MUTE >\
        < SAMPLE 1 ALL 005 031 102 102 BX 31 086 31 065 >");
    assert_eq!(c.name, "Lead <Vox>");
    assert_eq!((c.frequency_mhz, c.rf_dbm), (Some(578.35), Some(-34.0)));
    assert_eq!((c.antennas.as_deref(), c.linked), (Some("A"), Some(true)));
    assert_eq!(
        (c.battery_percent, c.battery_minutes),
        (Some(88), Some(125))
    );
    assert_eq!((c.muted, c.battery_low()), (Some(true), false));

    let four = fed("< SAMPLE 1 ALL 005 031 102 102 XBBB 31 083 31 068 31 069 31 072 >");
    assert_eq!(
        (four.antennas.as_deref(), four.rf_dbm),
        (Some("BCD"), Some(-37.0))
    );
    let two = fed("< SAMPLE 1 ALL 005 031 102 102 XX 31 060 31 060 BX 31 082 31 060 >");
    assert_eq!(
        (two.antennas.as_deref(), two.rf_dbm),
        (Some("A"), Some(-38.0))
    );
    // Unknown is not 255 %, and a transmitter that is gone has no battery.
    let unknown = fed("< REP 1 TX_BATT_CHARGE_PERCENT 255 >< REP 1 TX_BATT_MINS 65534 >");
    assert_eq!(
        (unknown.battery_percent, unknown.battery_minutes),
        (None, None)
    );
    assert!(!unknown.battery_low());
    let gone = fed(
        "< REP 1 TX_BATT_CHARGE_PERCENT 010 >< SAMPLE 1 ALL 000 000 000 000 XX 00 010 00 009 >",
    );
    assert_eq!((gone.linked, gone.battery_percent), (Some(false), None));
}

#[test]
fn ulxd_and_slxd() {
    let c = fed(
        "< REP 1 CHAN_NAME {Anna    } >< REP 1 FREQUENCY 530125 >< REP 1 BATT_CHARGE 012 >\
        < REP 1 BATT_RUN_TIME 00020 >< REP 1 TX_MUTE_STATUS OFF >< SAMPLE 1 ALL AX 068 035 >",
    );
    assert_eq!((c.name.as_str(), c.rf_dbm), ("Anna", Some(-60.0)));
    assert_eq!((c.antennas.as_deref(), c.muted), (Some("A"), Some(false)));
    assert!(c.battery_low());
    assert_eq!(fed("< SAMPLE 1 ALL XX 010 000 >").linked, Some(false));

    let c = fed("< REP 1 TX_MODEL SLXD2 >< REP 1 TX_BATT_BARS 001 >< SAMPLE 1 ALL 102 102 086 >");
    assert_eq!((c.linked, c.rf_dbm), (Some(true), Some(-34.0)));
    assert!(c.battery_low());
    let c = fed("< REP 1 TX_BATT_BARS 001 >< REP 1 TX_MODEL UNKNOWN >");
    assert_eq!((c.linked, c.battery_low()), (Some(false), false));
}

#[test]
fn a_stream_in_pieces_and_with_junk() {
    let mut r = Shure::default();
    let text = "junk> < REP ERR >< REP DEVICE_ID {AD4Q> 1} >\r\n< REP 2 CHAN_NAME {Boom   } >\r\n< REP 2 FREQUENCY 0600000 >< REP 77 CHAN_NAME {no} >";
    let mut asked = Vec::new();
    for b in text.as_bytes() {
        asked.extend(r.take(&[*b]));
    }
    assert_eq!(asked, ["< SET 2 METER_RATE 01000 >\r\n"]);
    assert_eq!(r.channels.len(), 1);
    assert_eq!(r.channels[&2].name, "Boom");
    r.take(&[b'<'; 100_000]);
    r.take(b" > < REP 2 CHAN_NAME {Lav} >");
    assert_eq!(r.channels[&2].name, "Lav", "junk stopped it for good");
}

#[test]
fn a_mic_that_is_back_is_asked_for_its_battery() {
    let mut r = Shure::default();
    r.take(b"< REP 1 BATT_CHARGE 080 >< SAMPLE 1 ALL AX 068 035 >");
    assert!(r.take(b"< SAMPLE 1 ALL XX 010 000 >").is_empty());
    assert_eq!(r.channels[&1].battery_percent, None);
    // The receiver tells only what changes, and the battery did not.
    let back = r.take(b"< SAMPLE 1 ALL AX 068 035 >");
    assert_eq!(back, ["< GET 1 ALL >\r\n"]);
    assert!(
        r.take(b"< REP 1 BATT_CHARGE 080 >< SAMPLE 1 ALL AX 068 035 >")
            .is_empty(),
        "asked once"
    );
    assert_eq!(r.channels[&1].battery_percent, Some(80));
}

#[test]
fn ew_dx() {
    let mut r = EwDx::default();
    let asked = r.ask();
    assert!(asked
        .iter()
        .all(|q| serde_json::from_str::<serde_json::Value>(q).is_ok()));
    assert!(r.take(
        br#"{"rx2":{"name":"EWDX-CH2","frequency":520000},"m":{"rx2":{"rssi":-61.5,"divi":2}}}"#
    ));
    assert!(r.take(br#"{"mates":{"tx2":{"battery":{"gauge":9,"lifetime":31},"mute":true}}}"#));
    let c = r.channels[&2].clone();
    assert_eq!(
        (c.name.as_str(), c.frequency_mhz),
        ("EWDX-CH2", Some(520.0))
    );
    assert_eq!((c.rf_dbm, c.antennas.as_deref()), (Some(-61.5), Some("B")));
    assert_eq!(
        (c.battery_percent, c.muted, c.battery_low()),
        (Some(9), Some(true), true)
    );
    // The transmitter is switched off: 424 comes, the receiver still speaks.
    for _ in 0..6 {
        r.ask();
        r.take(br#"{"osc":{"error":[{"mates":{"tx2":{"battery":{"gauge":[424]}}}}]}}"#);
        r.take(br#"{"m":{"rx2":{"rssi":-107,"divi":1}}}"#);
    }
    assert_eq!(r.channels[&2].battery_percent, None);
    // Nothing at all any more.
    (0..6).for_each(|_| drop(r.ask()));
    assert!(r.channels.is_empty());
    assert!(!r.take(b"not json") && !r.take(b"[1]"));
}
