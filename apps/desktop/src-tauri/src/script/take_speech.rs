//! Transcript of a finished take with the recogniser of the live-follow pack.
//!
//! The pack brings its own libraries, so this works on a computer without `whisper-cli`. It
//! also gives the time of every word. It runs at the lowest priority and stops at once when
//! a take starts.

use std::path::Path;

use rr_bwf::BwfReader;
use rr_intelligence::{TranscriptSegment, TranscriptWord};
use rr_storage::LiveFollowPackStatus;
use serde_json::Value;

use crate::script::live_follow::ffi::{ModelFiles, Recognizer};

/// Quiet sound after the end, so the last word is finished as well.
const TAIL_SECS: usize = 2;
/// The recogniser reports where a word begins. This is how long its last part may last.
const LAST_PART_SECS: f64 = 0.3;

/// The recogniser says a word begins this much later than it does (measured, 0.16 to 0.32 s).
const LATE_SECS: f64 = 0.25;
/// Before it has heard anybody, it misses the first words. So it hears this much of the
/// loudest part first, and then the take from the beginning.
const TASTE_SECS: usize = 4;

/// The mix of all tracks, half a second at a time.
struct Mix {
    file: BwfReader<std::io::BufReader<std::fs::File>>,
    block: Vec<f32>,
    ch: usize,
    step: usize,
}

impl Mix {
    fn open(wav: &Path) -> Result<Self, String> {
        let file = BwfReader::open(wav).map_err(|e| e.to_string())?;
        let f = &file.metadata().format;
        let (ch, step) = (
            usize::from(f.channels.max(1)),
            f.sample_rate.max(2) as usize / 2,
        );
        Ok(Self {
            file,
            block: Vec::new(),
            ch,
            step,
        })
    }

    /// `false` = the end of the file.
    fn next(&mut self, gain: f32, out: &mut Vec<f32>) -> Result<bool, String> {
        self.block.clear();
        out.clear();
        let got = self
            .file
            .read_frames_f32(self.step, &mut self.block)
            .map_err(|e| e.to_string())?;
        out.extend(
            self.block
                .chunks_exact(self.ch)
                .map(|f| (f.iter().sum::<f32>() * gain).clamp(-1.0, 1.0)),
        );
        Ok(got > 0)
    }
}

/// `None` = interrupted by a new take.
pub fn listen(
    wav: &Path,
    pack: &LiveFollowPackStatus,
    rolling: impl Fn() -> bool,
) -> Result<Option<Vec<TranscriptSegment>>, String> {
    let model = ModelFiles {
        encoder: pack.model_file("encoder.int8.onnx"),
        decoder: pack.model_file("decoder.int8.onnx"),
        joiner: pack.model_file("joiner.int8.onnx"),
        tokens: pack.model_file("tokens.txt"),
    };
    let mut rec = Recognizer::open(&pack.libs, &model, &pack.version)?;
    let mut mono = Vec::new();

    // Once through for the level and the loudest part.
    let mut scan = Mix::open(wav)?;
    let sr = scan.step as u32 * 2;
    let (mut peak, mut loudest, mut at, mut n) = (0.0f32, 0.0f32, 0usize, 0usize);
    while scan.next(1.0, &mut mono)? {
        if rolling() {
            return Ok(None);
        }
        let power: f32 = mono.iter().map(|x| x * x).sum();
        peak = mono.iter().fold(peak, |p, x| p.max(x.abs()));
        if power > loudest {
            (loudest, at) = (power, n);
        }
        n += 1;
    }
    let gain = (0.7 / peak.max(1e-6)).clamp(1.0, 30.0);

    let mut taste = Mix::open(wav)?;
    let from = at.saturating_sub(TASTE_SECS);
    let mut before = 0usize;
    for i in 0..from + TASTE_SECS * 2 {
        if rolling() {
            return Ok(None);
        }
        if !taste.next(gain, &mut mono)? {
            break;
        }
        if i >= from {
            before += mono.len();
            rec.accept(sr, &mono);
        }
    }
    mono.clear();
    mono.resize(taste.step * 2, 0.0);
    before += mono.len();
    rec.accept(sr, &mono);
    rec.reset();
    let shift = before as f64 / f64::from(sr) + LATE_SECS;

    let mut take = Mix::open(wav)?;
    let (mut out, mut tail) = (Vec::new(), TAIL_SECS * 2);
    loop {
        if rolling() {
            return Ok(None);
        }
        if !take.next(gain, &mut mono)? {
            if tail == 0 {
                break;
            }
            tail -= 1;
            mono.resize(take.step, 0.0);
        }
        rec.accept(sr, &mono);
        if rec.is_endpoint() {
            out.extend(segment(&rec.result(), shift));
            rec.reset();
        }
    }
    out.extend(segment(&rec.result(), shift));
    Ok(Some(out))
}

/// One phrase of the recogniser: its tokens with the time each one begins.
fn segment(result: &Value, shift: f64) -> Option<TranscriptSegment> {
    let tokens = result.get("tokens")?.as_array()?;
    let times = result.get("timestamps")?.as_array()?;
    let base = result
        .get("start_time")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let mut words: Vec<TranscriptWord> = Vec::new();
    for (tok, at) in tokens.iter().zip(times) {
        let (Some(tok), Some(at)) = (tok.as_str(), at.as_f64()) else {
            continue;
        };
        let (at, part) = (
            (base + at - shift).max(0.0),
            tok.trim_start_matches(['▁', ' ']),
        );
        match words.last_mut() {
            Some(w) if part.len() == tok.len() => {
                w.text.push_str(part);
                w.end_sec = at + LAST_PART_SECS;
            }
            _ => words.push(TranscriptWord {
                start_sec: at,
                end_sec: at + LAST_PART_SECS,
                text: part.to_owned(),
            }),
        }
    }
    words.retain(|w| !w.text.trim().is_empty());
    for i in 1..words.len() {
        let next = words[i].start_sec;
        words[i - 1].end_sec = words[i - 1].end_sec.min(next);
    }
    for (i, w) in words.iter_mut().enumerate() {
        w.text = as_written(&w.text, i == 0);
    }
    let (first, last) = (words.first()?, words.last()?);
    Some(TranscriptSegment {
        start_sec: first.start_sec,
        end_sec: last.end_sec,
        timecode: String::new(),
        text: words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" "),
        // This recogniser does not say how sure it is.
        confidence: 0.0,
        words,
    })
}

/// The recogniser answers in capitals only.
fn as_written(word: &str, first: bool) -> String {
    let low = word.to_lowercase();
    if first || low == "i" || low.starts_with("i'") {
        let mut c = low.chars();
        return c
            .next()
            .map(|a| a.to_uppercase().chain(c).collect())
            .unwrap_or_default();
    }
    low
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_become_words_with_their_own_times() {
        let r = serde_json::json!({
            "text": " WELL I'M HERE", "start_time": 10.0,
            "tokens": [" WE", "LL", " I", "'", "M", " HERE"],
            "timestamps": [0.4, 0.56, 1.0, 1.08, 1.12, 1.2]
        });
        let s = segment(&r, 2.0).expect("a phrase");
        assert_eq!(s.text, "Well I'm here");
        let t: Vec<_> = s
            .words
            .iter()
            .map(|w| {
                (
                    w.text.as_str(),
                    (w.start_sec * 100.0).round(),
                    (w.end_sec * 100.0).round(),
                )
            })
            .collect();
        assert_eq!(
            t,
            [
                ("Well", 840.0, 886.0),
                ("I'm", 900.0, 920.0),
                ("here", 920.0, 950.0)
            ]
        );
        assert!(segment(&serde_json::json!({"tokens": [], "timestamps": []}), 0.0).is_none());
    }

    /// Needs the pack and a recording: `RR_PACK` = models folder, `RR_SPEECH` = WAV file.
    #[test]
    #[ignore = "needs the downloaded speech pack"]
    fn hears_a_real_recording() {
        let dir = std::env::var("RR_PACK").expect("RR_PACK");
        let pack = rr_storage::live_follow_pack_status(Path::new(&dir));
        let wav = std::env::var("RR_SPEECH").expect("RR_SPEECH");
        let t = std::time::Instant::now();
        let out = listen(Path::new(&wav), &pack, || false)
            .expect("heard")
            .expect("done");
        for s in &out {
            println!("{:.2}-{:.2} {}", s.start_sec, s.end_sec, s.text);
            for w in &s.words {
                println!("W {:.2} {:.2} {}", w.start_sec, w.end_sec, w.text);
            }
        }
        println!("took {:?}", t.elapsed());
        assert!(listen(Path::new(&wav), &pack, || true)
            .expect("ok")
            .is_none());
    }
}
