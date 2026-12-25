//! Shure command strings over TCP: `< REP 1 CHAN_NAME {Anna    } >`.

use super::{RadioChannel, RadioChannels};

/// Longer than any message: what is not one by then is thrown away.
const LONGEST: usize = 4096;
/// Highest channel number that is believed (an AD4Q has four).
const CHANNELS: u16 = 8;

#[derive(Debug, Default)]
pub struct Shure {
    rest: Vec<u8>,
    pub channels: RadioChannels,
}

impl Shure {
    /// Sent after connecting: tell everything once.
    pub const ASK: &'static str = "< GET 0 ALL >\r\n";

    /// What came over the wire, in whatever pieces. Returns what to ask the receiver now.
    pub fn take(&mut self, bytes: &[u8]) -> Vec<String> {
        self.rest.extend_from_slice(bytes);
        let (mut questions, mut from) = (Vec::new(), 0);
        while let Some((start, end)) = message(&self.rest[from..]) {
            let text = String::from_utf8_lossy(&self.rest[from + start + 1..from + end]);
            let text = text.into_owned();
            questions.extend(self.read(&text));
            from += end + 1;
        }
        self.rest.drain(..from);
        if self.rest.len() > LONGEST {
            self.rest.clear();
        }
        questions
    }

    fn read(&mut self, text: &str) -> Option<String> {
        let (kind, rest) = text.trim().split_once(' ')?;
        let (channel, rest) = rest.trim_start().split_once(' ')?;
        let channel = channel.parse::<u16>().ok()?;
        if !(1..=CHANNELS).contains(&channel) {
            return None;
        }
        let new = !self.channels.contains_key(&channel);
        let (key, value) = rest.trim().split_once(' ')?;
        let (key, value) = (key, value.trim());
        let c = self.channels.entry(channel).or_default();
        let was_gone = c.linked == Some(false);
        match kind {
            "REP" => report(c, key, value),
            "SAMPLE" if key == "ALL" => sample(c, &value.split_whitespace().collect::<Vec<_>>()),
            _ => {}
        }
        if new {
            // The levels, once a second.
            Some(format!("< SET {channel} METER_RATE 01000 >\r\n"))
        } else if was_gone && c.linked == Some(true) {
            // It tells by itself only what changes, and the battery may be as it was.
            Some(format!("< GET {channel} ALL >\r\n"))
        } else {
            None
        }
    }
}

/// From `<` to the `>` that ends it. A name in `{}` may have both in it.
fn message(bytes: &[u8]) -> Option<(usize, usize)> {
    let start = bytes.iter().position(|b| *b == b'<')?;
    let mut in_name = false;
    for (i, b) in bytes.iter().enumerate().skip(start + 1) {
        match b {
            b'{' => in_name = true,
            b'}' => in_name = false,
            b'>' if !in_name => return Some((start, i)),
            _ => {}
        }
    }
    None
}

fn report(c: &mut RadioChannel, key: &str, value: &str) {
    match key {
        "CHAN_NAME" => value
            .trim_matches(['{', '}'])
            .trim()
            .clone_into(&mut c.name),
        "FREQUENCY" => c.frequency_mhz = value.parse::<f64>().ok().map(|khz| khz / 1000.0),
        "TX_BATT_CHARGE_PERCENT" | "BATT_CHARGE" => {
            c.battery_percent = value.parse().ok().filter(|v| *v <= 100);
        }
        "TX_BATT_BARS" | "BATT_BARS" => {
            c.battery_bars = value.parse().ok().filter(|v| *v <= 5);
        }
        // The three numbers above it say that it is not known.
        "TX_BATT_MINS" | "BATT_RUN_TIME" => {
            c.battery_minutes = value.parse().ok().filter(|v| *v < 65_533);
        }
        "TX_MUTE_STATUS" => c.muted = on_or_off(value),
        "TX_MUTE_MODE_STATUS" => {
            c.muted = match value {
                "MUTE" => Some(true),
                "UNKNOWN" => None,
                _ => Some(false),
            };
        }
        // The models that have no antenna lights say this when no transmitter is heard.
        "TX_MODEL" if value.trim_matches(['{', '}']).trim() == "UNKNOWN" => c.gone(),
        "TX_MODEL" => c.linked = Some(true),
        _ => {}
    }
}

fn on_or_off(value: &str) -> Option<bool> {
    match value {
        "ON" => Some(true),
        "OFF" => Some(false),
        _ => None,
    }
}

/// The levels. Each family sends its own fields.
fn sample(c: &mut RadioChannel, f: &[&str]) {
    let dbm = |field: &str, zero: f32| field.parse::<f32>().ok().map(|v| v - zero);
    match f {
        // ULX-D: antennas (AX, XB, AB, XX), level, audio.
        [antennas, level, _] if antennas.bytes().all(|b| b.is_ascii_alphabetic()) => {
            c.rf_dbm = dbm(level, 128.0);
            heard_at(c, antennas.chars().filter(|a| *a != 'X').collect());
        }
        // SLX-D: audio peak, audio, level.
        [_, _, level] => c.rf_dbm = dbm(level, 120.0),
        // Axient: quality and three of audio, then per frequency the lights of the antennas
        // (B = blue, R = red, X = off) and for each antenna its bar and level.
        [_, _, _, _, radio @ ..] => {
            let (mut antennas, mut best) = (String::new(), None::<f32>);
            let mut rest = radio;
            while let [lights, levels @ ..] = rest {
                let n = lights.len();
                if levels.len() < n * 2 {
                    return;
                }
                for (i, light) in lights.bytes().enumerate() {
                    let name = char::from(b'A' + (i as u8).min(3));
                    if light == b'B' && !antennas.contains(name) {
                        antennas.push(name);
                    }
                    let level = dbm(levels[i * 2 + 1], 120.0);
                    best = level.map(|l| best.map_or(l, |b| b.max(l))).or(best);
                }
                rest = &levels[n * 2..];
            }
            c.rf_dbm = best;
            heard_at(c, antennas);
        }
        _ => {}
    }
}

fn heard_at(c: &mut RadioChannel, antennas: String) {
    if antennas.is_empty() {
        c.gone();
    } else {
        c.linked = Some(true);
    }
    c.antennas = Some(antennas);
}
