//! What Mixing Station has told about the console so far.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use crate::console_signals::Signals;

/// The preamp of a channel. What the console does not tell is `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleInput {
    /// The socket it takes its sound from.
    pub source: Option<String>,
    /// In tenths of a dB.
    pub gain: Option<i64>,
    pub trim: Option<i64>,
    pub phantom: Option<bool>,
    pub pad: Option<bool>,
    pub inverted: Option<bool>,
}

/// A place where the console gives out sound.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsolePort {
    /// Its number for Mixing Station.
    pub id: usize,
    pub name: String,
    pub outputs: usize,
}

#[derive(Debug, Clone, Default)]
struct Preamp {
    gain: Option<i64>,
    phantom: Option<bool>,
    pad: Option<bool>,
}

impl Preamp {
    /// `gain`, `+48v` or `pad`.
    fn heard(&mut self, what: &str, value: &Value) {
        match what {
            "gain" => self.gain = tenths(value),
            "+48v" => self.phantom = value.as_bool(),
            "pad" => self.pad = value.as_bool(),
            _ => {}
        }
    }
}

/// One channel of the console, input or not.
#[derive(Debug, Clone, Default)]
pub(crate) struct Heard {
    pub name: String,
    pub color: Option<usize>,
    pub solo: bool,
    /// Its fader and its mute key. Not known = it is open.
    pub fader: Option<i64>,
    pub on: Option<bool>,
    trim: Option<i64>,
    inverted: Option<bool>,
    /// Up to four sources can be prepared (`A` to `D`), one is used.
    sources: BTreeMap<usize, u64>,
    active: usize,
    /// As the channel itself tells it, on consoles that do not number their preamps.
    own: Preamp,
}

impl Heard {
    pub fn heard(&mut self, what: &str, value: &Value) {
        let number = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok());
        match what {
            "cfg.name" => self.name = value.as_str().unwrap_or_default().trim().to_owned(),
            "cfg.color" => self.color = number(value),
            "cfg.srcSel" => self.active = number(value).unwrap_or_default(),
            "solo" => self.solo = value.as_bool() == Some(true),
            "mix.lvl" => self.fader = tenths(value),
            "mix.on" => self.on = value.as_bool(),
            "preamp.trim" => self.trim = tenths(value),
            "preamp.inv" => self.inverted = value.as_bool(),
            _ => {
                if let Some(preamp) = what.strip_prefix("headamp.") {
                    self.own.heard(preamp, value);
                }
                let slot = what.strip_prefix("routing.srcCfg.");
                if let Some(slot) = slot.and_then(|s| s.parse().ok()) {
                    match value.as_u64() {
                        Some(id) => self.sources.insert(slot, id),
                        None => self.sources.remove(&slot),
                    };
                }
            }
        }
    }

    /// Could sound that comes in go out again behind the fader?
    pub fn is_open(&self) -> bool {
        const DOWN: i64 = -600;
        self.on != Some(false) && self.fader.is_none_or(|f| f > DOWN)
    }
}

/// The sockets, the preamps and what goes out where.
#[derive(Debug, Clone, Default)]
pub(crate) struct Patch {
    pub ports: Vec<ConsolePort>,
    /// What each output of the chosen port gives out.
    outputs: BTreeMap<usize, u64>,
    pub out_signals: Signals,
    pub in_signals: Signals,
    preamps: BTreeMap<usize, Preamp>,
}

impl Patch {
    /// The body of `/console/data/paths/routing.out`.
    pub fn read_ports(&mut self, body: &Value) {
        let children = body["child"].as_object().into_iter().flatten();
        let port = |(id, port): (&String, &Value)| {
            let name = port["name"].as_str()?.trim();
            Some(ConsolePort {
                id: id.parse().ok()?,
                name: name.to_owned(),
                outputs: port["val"].as_array()?.len(),
            })
        };
        self.ports = children.filter_map(port).collect();
        self.ports.sort_by_key(|p| p.id);
    }

    pub fn output(&mut self, n: usize, value: &Value) {
        match value.as_u64() {
            Some(id) => self.outputs.insert(n, id),
            None => self.outputs.remove(&n),
        };
    }

    /// `0.gain`
    pub fn preamp(&mut self, path: &str, value: &Value) {
        if let Some((Ok(n), what)) = path.split_once('.').map(|(n, w)| (n.parse(), w)) {
            self.preamps.entry(n).or_default().heard(what, value);
        }
    }

    /// The channel (from 0) each output of the port gives out: the channel itself, or the socket
    /// it takes its sound from.
    pub fn channels(&self, all: &BTreeMap<usize, Heard>, first: usize) -> Vec<Option<usize>> {
        let mut sockets = BTreeMap::new();
        for (n, heard) in all.range(first..).rev() {
            // Two channels at one socket: the first one is it.
            if let Some(name) = self.source(heard) {
                sockets.insert(name, *n - first);
            }
        }
        let count = self.outputs.keys().next_back().map_or(0, |last| last + 1);
        let channel = |n: usize| {
            let id = *self.outputs.get(&n)?;
            let socket = || {
                self.out_signals
                    .name(id)
                    .and_then(|s| sockets.get(s).copied())
            };
            self.out_signals.channel(id).or_else(socket)
        };
        (0..count).map(channel).collect()
    }

    fn source_id(&self, heard: &Heard) -> Option<u64> {
        let id = heard.sources.get(&heard.active).copied();
        id.filter(|id| *id != 0)
    }

    fn source(&self, heard: &Heard) -> Option<&str> {
        self.in_signals.name(self.source_id(heard)?)
    }

    pub fn input(&self, heard: &Heard) -> ConsoleInput {
        let id = self.source_id(heard);
        let numbered = id.and_then(|id| self.in_signals.preamp(id));
        let own = heard.sources.is_empty().then_some(&heard.own);
        let preamp = numbered.and_then(|n| self.preamps.get(&n)).or(own);
        let preamp = preamp.cloned().unwrap_or_default();
        ConsoleInput {
            source: self.source(heard).map(|s| {
                let short = s.split_once(" - ").map_or(s, |(_, short)| short);
                short.to_owned()
            }),
            gain: preamp.gain,
            trim: heard.trim,
            phantom: preamp.phantom,
            pad: preamp.pad,
            inverted: heard.inverted,
        }
    }
}

#[allow(clippy::cast_possible_truncation)] // a level in dB
fn tenths(value: &Value) -> Option<i64> {
    value.as_f64().map(|v| (v * 10.0).round() as i64)
}
