//! Parse `whisper-cli --output-json-full` into sentence-sized, really-timed segments.
//!
//! whisper.cpp groups speech into long segments (often 5–10 s). Its full JSON also carries
//! every token with its own offsets and probability, so we cut segments at sentence ends
//! and report the mean token probability as the segment confidence.

use serde::Deserialize;

use crate::transcript::{TranscriptSegment, TranscriptWord};

#[derive(Deserialize)]
struct FullJson {
    #[serde(default)]
    transcription: Vec<JsonSegment>,
}

#[derive(Deserialize)]
struct JsonSegment {
    offsets: Offsets,
    #[serde(default)]
    text: String,
    #[serde(default)]
    tokens: Vec<JsonToken>,
}

#[derive(Deserialize)]
struct JsonToken {
    #[serde(default)]
    text: String,
    offsets: Offsets,
    #[serde(default)]
    p: f32,
}

#[derive(Deserialize, Clone, Copy)]
struct Offsets {
    from: i64,
    to: i64,
}

struct Building {
    text: String,
    start_ms: i64,
    end_ms: i64,
    p_sum: f32,
    p_n: u32,
    words: Vec<TranscriptWord>,
}

impl Building {
    fn new() -> Self {
        Self {
            text: String::new(),
            start_ms: -1,
            end_ms: 0,
            p_sum: 0.0,
            p_n: 0,
            words: Vec::new(),
        }
    }

    /// A part that starts with a space begins a new word, any other belongs to the last one.
    fn add_part(&mut self, tok: &JsonToken) {
        let end_sec = tok.offsets.to as f64 / 1000.0;
        let part = tok.text.trim();
        match self.words.last_mut() {
            Some(w) if !tok.text.starts_with(' ') => {
                w.text.push_str(part);
                w.end_sec = end_sec;
            }
            _ if part.is_empty() => {}
            _ => self.words.push(TranscriptWord {
                start_sec: tok.offsets.from as f64 / 1000.0,
                end_sec,
                text: part.to_owned(),
            }),
        }
    }

    fn flush(&mut self, base_tc: &str, out: &mut Vec<TranscriptSegment>) {
        let text = self.text.trim();
        if !text.is_empty() && self.start_ms >= 0 {
            let start_sec = self.start_ms as f64 / 1000.0;
            out.push(TranscriptSegment {
                start_sec,
                end_sec: (self.end_ms.max(self.start_ms)) as f64 / 1000.0,
                timecode: offset_timecode_approx(base_tc, start_sec),
                text: text.to_owned(),
                confidence: if self.p_n == 0 {
                    0.0
                } else {
                    self.p_sum / self.p_n as f32
                },
                words: std::mem::take(&mut self.words),
            });
        }
        *self = Self::new();
    }
}

fn is_special(token: &str) -> bool {
    let t = token.trim();
    t.starts_with("[_") || (t.starts_with("<|") && t.ends_with("|>"))
}

fn ends_sentence(token: &str) -> bool {
    let t = token.trim_end_matches(['"', '\'', ')']);
    t.ends_with('.') || t.ends_with('?') || t.ends_with('!')
}

/// Sentence-level segments with real start/end times and mean token confidence.
/// `base_timecode` is the take's start timecode, so each segment gets its own timecode.
pub fn parse_whisper_full_json(json: &str, base_timecode: &str) -> Vec<TranscriptSegment> {
    let Ok(doc) = serde_json::from_str::<FullJson>(json) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for seg in doc.transcription {
        let mut cur = Building::new();
        let spoken: Vec<&JsonToken> = seg.tokens.iter().filter(|t| !is_special(&t.text)).collect();
        if spoken.is_empty() {
            // Older builds without tokens: keep the whole segment with its own times.
            cur.text = seg.text.clone();
            cur.start_ms = seg.offsets.from;
            cur.end_ms = seg.offsets.to;
            cur.flush(base_timecode, &mut out);
            continue;
        }
        for tok in spoken {
            if cur.start_ms < 0 {
                cur.start_ms = tok.offsets.from;
            }
            cur.text.push_str(&tok.text);
            cur.add_part(tok);
            cur.end_ms = tok.offsets.to;
            cur.p_sum += tok.p;
            cur.p_n += 1;
            if ends_sentence(&tok.text) {
                cur.flush(base_timecode, &mut out);
            }
        }
        cur.flush(base_timecode, &mut out);
    }
    out
}

/// Add whole seconds to a `HH:MM:SS:FF` base timecode string (24-hour wrap safe).
fn offset_timecode_approx(base_tc: &str, offset_sec: f64) -> String {
    let parts: Vec<&str> = base_tc.split([':', ';']).collect();
    if parts.len() != 4 {
        return base_tc.to_owned();
    }
    let Ok(h) = parts[0].parse::<u64>() else {
        return base_tc.to_owned();
    };
    let Ok(m) = parts[1].parse::<u64>() else {
        return base_tc.to_owned();
    };
    let Ok(s) = parts[2].parse::<u64>() else {
        return base_tc.to_owned();
    };
    let ff = parts[3];
    let add = offset_sec.max(0.0).floor() as u64;
    let total = (h * 3600 + m * 60 + s + add) % 86_400;
    let nh = total / 3600;
    let nm = (total % 3600) / 60;
    let ns = total % 60;
    format!("{nh:02}:{nm:02}:{ns:02}:{ff}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_sentences_with_token_times_and_confidence() {
        let json = r#"{"transcription":[{"offsets":{"from":0,"to":8500},"text":" Hi there. Go.",
          "tokens":[
            {"text":"[_BEG_]","offsets":{"from":0,"to":0},"p":0.7},
            {"text":" Hi","offsets":{"from":120,"to":400},"p":0.8},
            {"text":" the","offsets":{"from":400,"to":700},"p":0.6},
            {"text":"re.","offsets":{"from":700,"to":900},"p":0.6},
            {"text":" Go.","offsets":{"from":2000,"to":2300},"p":0.9},
            {"text":"[_TT_425]","offsets":{"from":8500,"to":8500},"p":0.1}]}]}"#;
        let segs = parse_whisper_full_json(json, "01:00:00:00");
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].text, "Hi there.");
        assert!((segs[0].start_sec - 0.12).abs() < 1e-9);
        assert!((segs[0].end_sec - 0.9).abs() < 1e-9);
        assert!((segs[0].confidence - 2.0 / 3.0).abs() < 1e-6);
        let words: Vec<_> = segs[0]
            .words
            .iter()
            .map(|w| (w.text.as_str(), w.start_sec, w.end_sec))
            .collect();
        assert_eq!(words, [("Hi", 0.12, 0.4), ("there.", 0.4, 0.9)]);
        assert_eq!(segs[1].text, "Go.");
        assert!((segs[1].start_sec - 2.0).abs() < 1e-9);
        assert!(segs[1].timecode.starts_with("01:00:02"));
    }

    #[test]
    fn bad_json_yields_nothing() {
        assert!(parse_whisper_full_json("not json", "00:00:00:00").is_empty());
    }
}
