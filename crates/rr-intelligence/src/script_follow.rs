//! Live script follower: finds where the actors are in a scene from rough recognised words.
//!
//! A streaming recogniser hears the mix and produces imperfect words ("caught the boy" for
//! "cut the buoy"). We keep the last few heard words and locally align them (Smith-Waterman
//! over words, fuzzy word equality) against the scene's dialogue. Three or four words in a
//! row are nearly always unique inside one scene, so pickups that start anywhere lock on
//! within a couple of words, without anyone tapping a start line. Moving forward from the
//! last position is preferred; jumping back needs clearly stronger evidence.

use serde::{Deserialize, Serialize};

/// One spoken element of the scene, in script order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScriptLine {
    pub scene: String,
    pub element_id: String,
    pub character: String,
    pub text: String,
}

/// Where the follower believes the actors are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FollowPosition {
    pub element_id: String,
    pub line_index: usize,
    /// Word index inside the line's spoken text.
    pub word_index: usize,
    /// 0..1, how well the recent words matched.
    pub confidence: f32,
}

/// Recent words kept for alignment.
const HISTORY_WORDS: usize = 12;
/// Once the current utterance has this many words it is aligned on its own.
const FRESH_UTTERANCE_WORDS: usize = 4;
/// Minimum alignment score to accept a position (three matching words in a row = 6).
const MIN_SCORE: i32 = 5;
/// Extra score a backwards jump must beat the forward-preferring score by.
const BACKWARD_PENALTY: i32 = 3;
/// Another scene than the one expected needs two more matched words.
const OTHER_SCENE_PENALTY: i32 = 4;

#[derive(Debug, Clone)]
pub struct ScriptFollower {
    lines: Vec<ScriptLine>,
    words: Vec<String>,
    owner: Vec<usize>,
    word_in_line: Vec<usize>,
    committed: Vec<String>,
    current: Vec<String>,
    pos: Option<usize>,
    /// The scene on screen, and the one the actors are in now.
    start_scene: String,
    scene: String,
}

/// Lower-case words with stage directions in parentheses removed.
pub fn spoken_words(text: &str) -> Vec<String> {
    let mut depth = 0usize;
    let mut cleaned = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => cleaned.push(c),
            _ => {}
        }
    }
    cleaned
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '\u{2019}'))
        .map(|w| {
            w.trim_matches(|c| c == '\'' || c == '\u{2019}')
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

fn lcs_len(a: &[u8], b: &[u8]) -> usize {
    let mut prev = vec![0usize; b.len() + 1];
    for &x in a {
        let mut cur = vec![0usize; b.len() + 1];
        for (j, &y) in b.iter().enumerate() {
            cur[j + 1] = if x == y {
                prev[j] + 1
            } else {
                cur[j].max(prev[j + 1])
            };
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Words count as the same when equal or at least 75% similar (indel ratio).
fn similar(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (x, y) = (a.as_bytes(), b.as_bytes());
    if x.len() < 3 || y.len() < 3 {
        return false;
    }
    let total = x.len() + y.len();
    // Too different in length to pass, whatever the letters are.
    if 8 * x.len().min(y.len()) < 3 * total {
        return false;
    }
    4 * 2 * lcs_len(x, y) >= 3 * total
}

impl ScriptFollower {
    /// `scene`: where the actors are expected. The other scenes are known too, so a slate
    /// that names the wrong scene does not leave the follower in the dark.
    pub fn new(scene: &str, lines: Vec<ScriptLine>) -> Self {
        let mut words = Vec::new();
        let mut owner = Vec::new();
        let mut word_in_line = Vec::new();
        for (li, line) in lines.iter().enumerate() {
            for (wi, w) in spoken_words(&line.text).into_iter().enumerate() {
                words.push(w);
                owner.push(li);
                word_in_line.push(wi);
            }
        }
        Self {
            lines,
            words,
            owner,
            word_in_line,
            committed: Vec::new(),
            current: Vec::new(),
            pos: None,
            start_scene: scene.to_owned(),
            scene: scene.to_owned(),
        }
    }

    /// Forget everything heard (new take or new scene).
    pub fn reset(&mut self) {
        self.committed.clear();
        self.current.clear();
        self.pos = None;
        self.scene.clone_from(&self.start_scene);
    }

    pub fn position(&self) -> Option<FollowPosition> {
        self.pos.map(|p| self.position_at(p, 1.0))
    }

    fn position_at(&self, word: usize, confidence: f32) -> FollowPosition {
        let li = self.owner[word];
        FollowPosition {
            element_id: self.lines[li].element_id.clone(),
            line_index: li,
            word_index: self.word_in_line[word],
            confidence,
        }
    }

    /// The recogniser finished an utterance: keep its words as context for the next one.
    pub fn end_utterance(&mut self) {
        self.committed.append(&mut self.current);
        let excess = self.committed.len().saturating_sub(HISTORY_WORDS);
        self.committed.drain(..excess);
    }

    /// Feed the recogniser's current (partial) text for the ongoing utterance.
    /// Returns a position when the follower is confident where the actors are.
    pub fn feed_partial(&mut self, utterance_text: &str) -> Option<FollowPosition> {
        let words = spoken_words(utterance_text);
        if words == self.current {
            return None;
        }
        self.current = words;
        // Older utterances only give context while the new one is still short, so a
        // restart ("back to one") is not outvoted by the words heard before it.
        let context: &[String] = if self.current.len() >= FRESH_UTTERANCE_WORDS {
            &[]
        } else {
            &self.committed
        };
        let mut heard: Vec<&str> = context
            .iter()
            .chain(self.current.iter())
            .map(String::as_str)
            .collect();
        let excess = heard.len().saturating_sub(HISTORY_WORDS);
        heard.drain(..excess);
        if heard.len() < 2 || self.words.is_empty() {
            return None;
        }
        let (score, end) = self.align(&heard)?;
        if score < MIN_SCORE {
            return None;
        }
        self.pos = Some(end);
        self.scene.clone_from(&self.lines[self.owner[end]].scene);
        let confidence = (score as f32 / (2.0 * heard.len() as f32)).clamp(0.0, 1.0);
        Some(self.position_at(end, confidence))
    }

    /// Best local alignment that ends at the newest heard word: (score, scene word index).
    fn align(&self, heard: &[&str]) -> Option<(i32, usize)> {
        let m = self.words.len();
        let mut prev = vec![0i32; m + 1];
        let mut best: Option<(i32, usize)> = None;
        for (i, h) in heard.iter().enumerate() {
            let mut cur = vec![0i32; m + 1];
            for j in 1..=m {
                let diag = prev[j - 1]
                    + if similar(h, &self.words[j - 1]) {
                        2
                    } else {
                        -1
                    };
                cur[j] = 0.max(diag).max(prev[j] - 1).max(cur[j - 1] - 1);
            }
            if i + 1 == heard.len() {
                for (j, &raw) in cur.iter().enumerate().skip(1) {
                    let backwards = self.pos.is_some_and(|p| j - 1 + 3 < p);
                    let elsewhere = self.lines[self.owner[j - 1]].scene != self.scene;
                    let score = raw
                        - if elsewhere {
                            OTHER_SCENE_PENALTY
                        } else if backwards {
                            BACKWARD_PENALTY
                        } else {
                            0
                        };
                    if best.is_none_or(|(s, _)| score > s) {
                        best = Some((score, j - 1));
                    }
                }
            }
            prev = cur;
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene() -> ScriptFollower {
        let l = |id: &str, ch: &str, t: &str| ScriptLine {
            scene: "14".into(),
            element_id: id.into(),
            character: ch.into(),
            text: t.into(),
        };
        ScriptFollower::new(
            "14",
            vec![
            l("d1", "MARA", "You're going to say it."),
            l("d2", "JUNE", "I'm not going to say anything."),
            l("d3", "MARA", "You're saying it with your face."),
            l("d4", "JUNE", "(beat) Somebody cut the buoy. Out there. In this."),
            l("d5", "MARA", "That's what I said."),
            l("d6", "JUNE", "Then somebody wanted a boat on those rocks tonight. And it wasn't supposed to be yours."),
        ],
        )
    }

    fn at(f: &mut ScriptFollower, text: &str) -> Option<String> {
        f.feed_partial(text).map(|p| p.element_id)
    }

    #[test]
    fn strips_directions_and_punctuation() {
        assert_eq!(
            spoken_words("(beat) Somebody cut the buoy."),
            ["somebody", "cut", "the", "buoy"]
        );
    }

    #[test]
    fn pickup_mid_scene_locks_from_misheard_words() {
        let mut f = scene();
        assert_eq!(at(&mut f, "SOMEBODY"), None);
        assert_eq!(
            at(&mut f, "SOMEBODY CAUGHT THE BOY OUT THERE").as_deref(),
            Some("d4")
        );
        f.end_utterance();
        assert_eq!(at(&mut f, "THAT'S WHAT I SAID").as_deref(), Some("d5"));
        f.end_utterance();
        assert_eq!(
            at(&mut f, "THEN SOMEBODY WANTED A BOAT").as_deref(),
            Some("d6")
        );
    }

    #[test]
    fn follows_from_the_top_and_tells_similar_lines_apart() {
        let mut f = scene();
        assert_eq!(at(&mut f, "you're going to say it").as_deref(), Some("d1"));
        f.end_utterance();
        assert_eq!(
            at(&mut f, "i'm not going to say anything").as_deref(),
            Some("d2")
        );
        f.end_utterance();
        assert_eq!(
            at(&mut f, "you're saying it with your face").as_deref(),
            Some("d3")
        );
    }

    #[test]
    fn random_chatter_does_not_move_the_highlight() {
        let mut f = scene();
        assert_eq!(
            at(&mut f, "you're saying it with your face").as_deref(),
            Some("d3")
        );
        f.end_utterance();
        assert_eq!(at(&mut f, "okay can we go again from the top please"), None);
        assert_eq!(f.position().map(|p| p.element_id).as_deref(), Some("d3"));
    }

    #[test]
    fn going_back_to_one_needs_clear_evidence() {
        let mut f = scene();
        assert_eq!(
            at(&mut f, "then somebody wanted a boat on those rocks").as_deref(),
            Some("d6")
        );
        f.end_utterance();
        f.end_utterance();
        let mut f2 = f.clone();
        f2.reset();
        assert_eq!(at(&mut f2, "you're going to say it").as_deref(), Some("d1"));
        assert_eq!(at(&mut f, "you're going to say it").as_deref(), Some("d1"));
    }

    /// The slate says 12, the actors play 14: the lines of 14 light up all the same, but a
    /// few words that happen to be in another scene do not pull the page away.
    #[test]
    fn a_wrong_slate_does_not_leave_it_in_the_dark() {
        let l = |scene: &str, id: &str, t: &str| ScriptLine {
            scene: scene.into(),
            element_id: id.into(),
            character: "X".into(),
            text: t.into(),
        };
        let mut f = ScriptFollower::new(
            "12",
            vec![
                l("12", "a1", "Tell me the Marigold came back."),
                l("12", "a2", "I rang the coast guard. They outrank you."),
                l("14", "b1", "I'm not going to say anything."),
                l("14", "b2", "Somebody cut the buoy. Out there. In this."),
                l("14", "b3", "That's what I said."),
            ],
        );
        assert_eq!(at(&mut f, "what i said"), None);
        f.end_utterance();
        assert_eq!(at(&mut f, "i rang the coast guard").as_deref(), Some("a2"));
        f.end_utterance();
        assert_eq!(
            at(&mut f, "i'm not going to say anything").as_deref(),
            Some("b1")
        );
        f.end_utterance();
        assert_eq!(at(&mut f, "that's what i said").as_deref(), Some("b3"));
        f.reset();
        assert_eq!(
            at(&mut f, "what i said"),
            None,
            "a new take starts at the slate's scene"
        );
    }
}
