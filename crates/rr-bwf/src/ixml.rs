//! iXML 2.10 production audio metadata types and serialization (`iXML` chunk).

use quick_xml::events::{BytesDecl, BytesEnd, BytesStart, BytesText, Event};
use quick_xml::Writer;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{BwfError, Result};
use crate::ixml_parser::parse_ixml;

/// Official iXML 2.10 XML namespace.
pub const IXML_NAMESPACE: &str = "http://www.ixml.info/ns/ixml/2.10";
/// Default film timecode rate per `docs/DECISIONS_Q1_Q30.md` Q6 (`23.976 fps`).
pub const DEFAULT_TIMECODE_RATE: &str = "24000/1001";
/// Default film Sound Roll per `docs/DECISIONS_Q1_Q30.md` Q2.
pub const DEFAULT_ROLL: &str = "S001";
/// Default zero-padded Take number per `docs/DECISIONS_Q1_Q30.md` Q1.
pub const DEFAULT_TAKE: &str = "01";

/// Functional role of an audio track inside `TRACK_LIST`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TrackFunction {
    /// Mixdown track (`MIX`).
    Mix,
    /// Isolated source track (`ISO`).
    #[default]
    Iso,
}

impl TrackFunction {
    /// iXML string representation (`MIX` or `ISO`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mix => "MIX",
            Self::Iso => "ISO",
        }
    }

    /// Parse case-insensitively from iXML text.
    pub fn parse(s: &str) -> Self {
        if s.trim().eq_ignore_ascii_case("MIX") {
            Self::Mix
        } else {
            Self::Iso
        }
    }
}

/// Per-channel metadata entry inside `<TRACK_LIST>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackInfo {
    /// Logical 1-based channel number (preserved across disarmed gaps).
    pub channel_index: u16,
    /// 1-based contiguous interleave position inside the WAV `data` chunk.
    pub interleave_index: u16,
    /// Human-readable track name (e.g., `"Mix L"`, `"Boom"`, `"Lav 1"`).
    pub name: String,
    /// Track role (`MIX` or `ISO`).
    pub function: TrackFunction,
}

/// Timecode rate and sample rate block (`<SPEED>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeedInfo {
    /// Rational timecode rate string (e.g., `"24000/1001"`, `"24/1"`, `"25/1"`, `"30000/1001"`, `"30/1"`).
    pub timecode_rate: String,
    /// Optional drop-frame indicator (`"NDF"` or `"DF"`).
    pub timecode_flag: Option<String>,
    /// Audio sample rate in Hz.
    pub sample_rate: u32,
}

impl Default for SpeedInfo {
    fn default() -> Self {
        Self {
            timecode_rate: DEFAULT_TIMECODE_RATE.to_owned(),
            timecode_flag: Some("NDF".to_owned()),
            sample_rate: 48_000,
        }
    }
}

/// Complete iXML 2.10 production metadata block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IxmlMetadata {
    pub project: String,
    pub scene: String,
    pub take: String,
    pub tape: String,
    pub circled: bool,
    pub wild_track: bool,
    pub false_take: bool,
    pub note: String,
    pub file_uid: String,
    pub ubits: String,
    pub speed: SpeedInfo,
    pub tracks: Vec<TrackInfo>,
}

impl Default for IxmlMetadata {
    fn default() -> Self {
        Self {
            project: "UNTITLED".to_owned(),
            scene: "1".to_owned(),
            take: DEFAULT_TAKE.to_owned(),
            tape: DEFAULT_ROLL.to_owned(),
            circled: false,
            wild_track: false,
            false_take: false,
            note: String::new(),
            file_uid: Uuid::new_v4().to_string(),
            ubits: "00 00 00 00".to_owned(),
            speed: SpeedInfo::default(),
            tracks: default_tracks(2),
        }
    }
}

/// Generate sensible default track names/functions for `channels` tracks (`docs/BWF_IXML_SPEC.md` §3.4).
pub fn default_tracks(channels: u16) -> Vec<TrackInfo> {
    (1..=channels)
        .map(|idx| {
            let (name, function) = match (channels, idx) {
                (1, 1) => ("Mix".to_owned(), TrackFunction::Mix),
                (_, 1) => ("Mix L".to_owned(), TrackFunction::Mix),
                (_, 2) => ("Mix R".to_owned(), TrackFunction::Mix),
                (_, 3) => ("Boom".to_owned(), TrackFunction::Iso),
                (_, n) => (format!("Lav {}", n - 3), TrackFunction::Iso),
            };
            TrackInfo {
                channel_index: idx,
                interleave_index: idx,
                name,
                function,
            }
        })
        .collect()
}

/// Derive a deterministic per-track monophonic `FILE_UID` encoding `track_index` in the last 4 hex digits.
pub fn mono_file_uid(base_uid: &str, track_index_1based: u16) -> String {
    if base_uid.len() >= 4 {
        let prefix = &base_uid[..base_uid.len() - 4];
        format!("{prefix}{track_index_1based:04x}")
    } else {
        format!("{base_uid}-{track_index_1based:04x}")
    }
}

impl IxmlMetadata {
    /// Serialize to a UTF-8 iXML 2.10 XML document (no BOM).
    pub fn to_xml(&self) -> Result<String> {
        let mut w = Writer::new_with_indent(Vec::with_capacity(1024), b' ', 2);
        w.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), None)))?;

        let mut root = BytesStart::new("BWFXML");
        root.push_attribute(("xmlns", IXML_NAMESPACE));
        root.push_attribute(("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance"));
        root.push_attribute((
            "xsi:schemaLocation",
            "http://www.ixml.info/ns/ixml/2.10 ixml_2.10.xsd",
        ));
        w.write_event(Event::Start(root))?;

        write_elem(&mut w, "IXML_VERSION", "2.10")?;
        write_elem(&mut w, "PROJECT", &self.project)?;
        write_elem(&mut w, "SCENE", &self.scene)?;
        write_elem(&mut w, "TAKE", &self.take)?;
        write_elem(&mut w, "TAPE", &self.tape)?;
        write_elem(&mut w, "CIRCLED", bool_str(self.circled))?;
        write_elem(&mut w, "WILD_TRACK", bool_str(self.wild_track))?;
        write_elem(&mut w, "FALSE_TAKE", bool_str(self.false_take))?;
        write_elem(&mut w, "NOTE", &self.note)?;
        write_elem(&mut w, "FILE_UID", &self.file_uid)?;
        write_elem(&mut w, "UBITS", &self.ubits)?;

        w.write_event(Event::Start(BytesStart::new("SPEED")))?;
        write_elem(&mut w, "TIMECODE_RATE", &self.speed.timecode_rate)?;
        if let Some(flag) = &self.speed.timecode_flag {
            write_elem(&mut w, "TIMECODE_FLAG", flag)?;
        }
        let sr = self.speed.sample_rate.to_string();
        write_elem(&mut w, "SAMPLE_RATE", &sr)?;
        write_elem(&mut w, "FILE_SAMPLE_RATE", &sr)?;
        w.write_event(Event::End(BytesEnd::new("SPEED")))?;

        w.write_event(Event::Start(BytesStart::new("TRACK_LIST")))?;
        write_elem(&mut w, "TRACK_COUNT", &self.tracks.len().to_string())?;
        for trk in &self.tracks {
            w.write_event(Event::Start(BytesStart::new("TRACK")))?;
            write_elem(&mut w, "CHANNEL_INDEX", &trk.channel_index.to_string())?;
            write_elem(
                &mut w,
                "INTERLEAVE_INDEX",
                &trk.interleave_index.to_string(),
            )?;
            write_elem(&mut w, "NAME", &trk.name)?;
            write_elem(&mut w, "FUNCTION", trk.function.as_str())?;
            w.write_event(Event::End(BytesEnd::new("TRACK")))?;
        }
        w.write_event(Event::End(BytesEnd::new("TRACK_LIST")))?;
        w.write_event(Event::End(BytesEnd::new("BWFXML")))?;

        String::from_utf8(w.into_inner()).map_err(|e| BwfError::Xml(e.to_string()))
    }

    /// Parse an iXML document from UTF-8 text (tolerant of NUL padding and unknown tags).
    pub fn from_xml(xml: &str) -> Result<Self> {
        parse_ixml(xml)
    }
}

fn write_elem(w: &mut Writer<Vec<u8>>, name: &str, text: &str) -> Result<()> {
    w.write_event(Event::Start(BytesStart::new(name)))?;
    if !text.is_empty() {
        w.write_event(Event::Text(BytesText::new(text)))?;
    }
    w.write_event(Event::End(BytesEnd::new(name)))?;
    Ok(())
}

fn bool_str(v: bool) -> &'static str {
    if v {
        "TRUE"
    } else {
        "FALSE"
    }
}
