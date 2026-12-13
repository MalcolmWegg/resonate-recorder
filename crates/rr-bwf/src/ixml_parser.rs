//! Tolerant iXML 2.10 XML parser.

use quick_xml::events::Event;
use quick_xml::Reader;

use crate::error::{BwfError, Result};
use crate::ixml::{IxmlMetadata, SpeedInfo, TrackFunction, TrackInfo};

/// Parse an iXML document from UTF-8 text (tolerant of NUL padding and unknown tags).
pub fn parse_ixml(xml: &str) -> Result<IxmlMetadata> {
    let trimmed = xml.trim_end_matches('\0').trim();
    let mut reader = Reader::from_str(trimmed);
    reader.config_mut().trim_text(false);

    let mut meta = IxmlMetadata {
        project: String::new(),
        scene: String::new(),
        take: String::new(),
        tape: String::new(),
        circled: false,
        wild_track: false,
        false_take: false,
        note: String::new(),
        file_uid: String::new(),
        ubits: String::new(),
        speed: SpeedInfo {
            timecode_rate: String::new(),
            timecode_flag: None,
            sample_rate: 0,
        },
        tracks: Vec::new(),
    };

    let mut stack: Vec<String> = Vec::new();
    let mut current_track: Option<TrackInfo> = None;
    let mut text_buf = String::new();
    let mut saw_root = false;

    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                let tag = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                if tag == "BWFXML" {
                    saw_root = true;
                } else if tag == "TRACK" {
                    current_track = Some(TrackInfo {
                        channel_index: 0,
                        interleave_index: 0,
                        name: String::new(),
                        function: TrackFunction::Iso,
                    });
                }
                text_buf.clear();
                stack.push(tag);
            }
            Event::Text(e) => {
                text_buf.push_str(&e.unescape()?);
            }
            Event::End(e) => {
                let tag = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                let val = text_buf.trim().to_owned();
                apply_ixml_field(&mut meta, &mut current_track, &stack, &tag, val);
                if tag == "TRACK" {
                    if let Some(t) = current_track.take() {
                        meta.tracks.push(t);
                    }
                }
                stack.pop();
                text_buf.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }

    if !saw_root {
        return Err(BwfError::Xml("missing <BWFXML> root element".into()));
    }
    Ok(meta)
}

fn apply_ixml_field(
    meta: &mut IxmlMetadata,
    current_track: &mut Option<TrackInfo>,
    stack: &[String],
    tag: &str,
    val: String,
) {
    let parent = stack
        .len()
        .checked_sub(2)
        .and_then(|i| stack.get(i))
        .map(String::as_str);
    match (parent, tag) {
        (Some("BWFXML"), "PROJECT") => meta.project = val,
        (Some("BWFXML"), "SCENE") => meta.scene = val,
        (Some("BWFXML"), "TAKE") => meta.take = val,
        (Some("BWFXML"), "TAPE") => meta.tape = val,
        (Some("BWFXML"), "CIRCLED") => meta.circled = parse_bool(&val),
        (Some("BWFXML"), "WILD_TRACK") => meta.wild_track = parse_bool(&val),
        (Some("BWFXML"), "FALSE_TAKE") => meta.false_take = parse_bool(&val),
        (Some("BWFXML"), "NOTE") => meta.note = val,
        (Some("BWFXML"), "FILE_UID") => meta.file_uid = val,
        (Some("BWFXML"), "UBITS") => meta.ubits = val,
        (Some("SPEED"), "TIMECODE_RATE") => meta.speed.timecode_rate = val,
        (Some("SPEED"), "TIMECODE_FLAG") if !val.is_empty() => meta.speed.timecode_flag = Some(val),
        (Some("SPEED"), "SAMPLE_RATE" | "FILE_SAMPLE_RATE") => {
            if meta.speed.sample_rate == 0 {
                if let Ok(sr) = val.parse::<u32>() {
                    meta.speed.sample_rate = sr;
                }
            }
        }
        (Some("TRACK"), "CHANNEL_INDEX") => {
            if let (Some(t), Ok(v)) = (current_track.as_mut(), val.parse::<u16>()) {
                t.channel_index = v;
            }
        }
        (Some("TRACK"), "INTERLEAVE_INDEX") => {
            if let (Some(t), Ok(v)) = (current_track.as_mut(), val.parse::<u16>()) {
                t.interleave_index = v;
            }
        }
        (Some("TRACK"), "NAME") => {
            if let Some(t) = current_track.as_mut() {
                t.name = val;
            }
        }
        (Some("TRACK"), "FUNCTION") => {
            if let Some(t) = current_track.as_mut() {
                t.function = TrackFunction::parse(&val);
            }
        }
        _ => {}
    }
}

fn parse_bool(s: &str) -> bool {
    s.eq_ignore_ascii_case("TRUE") || s == "1"
}
