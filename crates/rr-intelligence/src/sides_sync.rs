//! Character->Track auto-matching, Q52 Pinned Script Sound Cues (project-scoped NDA),
//! Live Auto-Follow Engine (Q51 Dual Dialogue + manual/DPC pause + NEXT speaker pulse),
//! and Post-Record Line-to-Take playback linking (`SIDES_INTEGRATION.md` §3–4).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::sides_model::{
    CharacterTrackMap, DialogueBlock, LineTakeBadge, PinnedScriptCue, ScriptElement, SidesDocument,
    SidesScene, TrackBinding,
};
use crate::transcript::{resolve_intelligence_dir, write_atomic, TakeTranscript};
use crate::whisper::DPC_PAUSE_THRESHOLD_US;

/// Auto-match speaking Characters in `doc` to cart tracks using case-insensitive name matching.
pub fn auto_match_character_tracks(
    doc: &SidesDocument,
    tracks: &[TrackBinding],
) -> CharacterTrackMap {
    let mut map = CharacterTrackMap::new();
    for character in doc.all_characters() {
        let first_word = character.split_whitespace().next().unwrap_or(&character);
        if let Some(found) = tracks.iter().find(|t| {
            let up = t.track_name.to_uppercase();
            up.contains(&character) || (!first_word.is_empty() && up.contains(first_word))
        }) {
            map.insert(character, found.clone());
        }
    }
    map
}

/// Hint telling the mixer & boom op who speaks immediately next (`NEXT: CH 06 SARAH`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextSpeakerHint {
    pub element_id: String,
    pub characters: Vec<String>,
    pub track_indices: Vec<usize>,
    pub label: String,
    pub is_dual_dialogue: bool,
}

/// Current live Auto-Follow state for the active scene.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AutoFollowState {
    pub enabled: bool,
    pub manual_paused: bool,
    pub dpc_paused: bool,
    pub active_scene: String,
    pub active_element_id: Option<String>,
    /// Active speaker track indices (2 entries during Q51 Dual Dialogue).
    pub active_tracks: Vec<usize>,
    pub next_speaker: Option<NextSpeakerHint>,
}

/// Live fuzzy auto-follow engine matching spoken words against active scene dialogue.
#[derive(Debug, Clone)]
pub struct AutoFollowEngine {
    pub state: AutoFollowState,
    current_index: usize,
}

impl Default for AutoFollowEngine {
    fn default() -> Self {
        Self::new(false)
    }
}

impl AutoFollowEngine {
    /// Post-take transcription is default; live auto-follow is toggleable (`BUILD_PLAN.md` M7).
    pub fn new(enabled: bool) -> Self {
        Self {
            state: AutoFollowState {
                enabled,
                ..AutoFollowState::default()
            },
            current_index: 0,
        }
    }

    /// Auto-scene jump when `SCENE` changes on the cart (`SIDES_INTEGRATION.md` §4).
    pub fn jump_to_scene(
        &mut self,
        scene_number: &str,
        doc: &SidesDocument,
        bindings: &CharacterTrackMap,
    ) {
        self.state.active_scene = scene_number.to_owned();
        self.state.manual_paused = false;
        self.current_index = 0;
        self.state.active_element_id = None;
        self.state.active_tracks.clear();
        self.state.next_speaker = doc
            .find_scene(scene_number)
            .and_then(|s| next_speaker_from(s, 0, bindings));
    }

    /// Pause auto-follow immediately on manual touch/scroll until re-engaged.
    pub fn pause_from_manual_scroll(&mut self) {
        self.state.manual_paused = true;
    }

    /// Resume auto-follow after manual scroll pause.
    pub fn resume_auto_follow(&mut self) {
        self.state.manual_paused = false;
        self.state.enabled = true;
    }

    /// Update live DPC latency; spikes `> 1.0 ms` auto-pause live auto-follow.
    pub fn update_dpc_latency_us(&mut self, dpc_us: u64) {
        self.state.dpc_paused = dpc_us > DPC_PAUSE_THRESHOLD_US;
    }

    /// Feed a live transcript phrase and advance the active line + NEXT speaker pulse.
    pub fn feed_live_phrase(
        &mut self,
        spoken: &str,
        doc: &SidesDocument,
        bindings: &CharacterTrackMap,
    ) -> &AutoFollowState {
        if !self.state.enabled || self.state.manual_paused || self.state.dpc_paused {
            return &self.state;
        }
        let Some(scene) = doc.find_scene(&self.state.active_scene) else {
            return &self.state;
        };
        let spoken_tokens = tokenize(spoken);
        if spoken_tokens.is_empty() {
            return &self.state;
        }

        // Search forward in a local window around `current_index` (favoring forward progression).
        let window_start = self.current_index.saturating_sub(1);
        let window_end = (self.current_index + 6).min(scene.elements.len());
        let mut best: Option<(usize, f32)> = None;

        for (idx, elem) in scene
            .elements
            .iter()
            .enumerate()
            .take(window_end)
            .skip(window_start)
        {
            let text = element_spoken_text(elem);
            if text.is_empty() {
                continue;
            }
            let score = word_overlap_score(&spoken_tokens, &tokenize(&text));
            if score >= 0.34 && best.is_none_or(|(_, b)| score > b) {
                best = Some((idx, score));
            }
        }

        if let Some((matched_idx, _)) = best {
            self.current_index = matched_idx;
            let elem = &scene.elements[matched_idx];
            self.state.active_element_id = Some(elem.id().to_owned());
            self.state.active_tracks = elem
                .characters()
                .iter()
                .filter_map(|c| bindings.get(&c.to_uppercase()).map(|b| b.track_index))
                .collect();
            self.state.next_speaker = next_speaker_from(scene, matched_idx + 1, bindings);
        }
        &self.state
    }
}

/// Post-record Line-to-Take Linker (`SIDES_INTEGRATION.md` §4):
/// aligns a completed `TakeTranscript` against the active scene's dialogue blocks and attaches
/// clickable `LineTakeBadge`s (`T01 01:18:24`) so editors/mixers can jump Take Review Playback.
pub fn link_transcript_to_sides(doc: &mut SidesDocument, transcript: &TakeTranscript) -> usize {
    let Some(scene) = doc.find_scene_mut(&transcript.scene) else {
        return 0;
    };
    let take_label = format!("T{:02}", transcript.take);
    let mut linked = 0usize;

    for elem in &mut scene.elements {
        match elem {
            ScriptElement::Dialogue { block, .. } => {
                if attach_best_segment(block, transcript, &take_label) {
                    linked += 1;
                }
            }
            ScriptElement::DualDialogue { left, right, .. } => {
                if attach_best_segment(left, transcript, &take_label) {
                    linked += 1;
                }
                if attach_best_segment(right, transcript, &take_label) {
                    linked += 1;
                }
            }
            ScriptElement::Action { .. } => {}
        }
    }
    linked
}

fn attach_best_segment(
    block: &mut DialogueBlock,
    transcript: &TakeTranscript,
    take_label: &str,
) -> bool {
    let line_tokens = tokenize(&block.spoken_text());
    if line_tokens.is_empty() {
        return false;
    }
    let mut best_seg: Option<(usize, f32)> = None;
    for (i, seg) in transcript.segments.iter().enumerate() {
        let score = word_overlap_score(&tokenize(&seg.text), &line_tokens);
        if score >= 0.35 && best_seg.is_none_or(|(_, b)| score > b) {
            best_seg = Some((i, score));
        }
    }
    let Some((seg_idx, score)) = best_seg else {
        return false;
    };
    let seg = &transcript.segments[seg_idx];
    if block
        .take_links
        .iter()
        .any(|b| b.take_id == transcript.take_id)
    {
        return false;
    }
    block.take_links.push(LineTakeBadge {
        take_id: transcript.take_id.clone(),
        roll: transcript.roll.clone(),
        scene: transcript.scene.clone(),
        take_label: take_label.to_owned(),
        timecode: seg.timecode.clone(),
        offset_sec: seg.start_sec,
        match_score: score,
    });
    true
}

/// Persist Q52 Pinned Script Sound Cues strictly inside `<project_dir>/.resonate/intelligence/cues.json`.
pub fn save_pinned_cues_nda(project_dir: &Path, cues: &[PinnedScriptCue]) -> Result<PathBuf> {
    let path = resolve_intelligence_dir(project_dir).join("cues.json");
    let bytes = serde_json::to_vec_pretty(cues)?;
    write_atomic(&path, &bytes)?;
    Ok(path)
}

/// Load Q52 Pinned Script Sound Cues from the project folder.
pub fn load_pinned_cues_nda(project_dir: &Path) -> Result<Vec<PinnedScriptCue>> {
    let path = resolve_intelligence_dir(project_dir).join("cues.json");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let raw = fs::read(&path)?;
    Ok(serde_json::from_slice(&raw)?)
}

fn next_speaker_from(
    scene: &SidesScene,
    start_idx: usize,
    bindings: &CharacterTrackMap,
) -> Option<NextSpeakerHint> {
    for elem in scene.elements.iter().skip(start_idx) {
        let chars: Vec<String> = elem
            .characters()
            .into_iter()
            .map(ToOwned::to_owned)
            .collect();
        if chars.is_empty() {
            continue;
        }
        let mut tracks = Vec::new();
        let mut parts = Vec::new();
        for ch in &chars {
            if let Some(b) = bindings.get(&ch.to_uppercase()) {
                tracks.push(b.track_index);
                parts.push(format!("CH {:02} {}", b.channel_number, ch));
            } else {
                parts.push(ch.clone());
            }
        }
        let is_dual = matches!(elem, ScriptElement::DualDialogue { .. });
        return Some(NextSpeakerHint {
            element_id: elem.id().to_owned(),
            characters: chars,
            track_indices: tracks,
            label: format!("NEXT: {}", parts.join(" + ")),
            is_dual_dialogue: is_dual,
        });
    }
    None
}

fn element_spoken_text(elem: &ScriptElement) -> String {
    match elem {
        ScriptElement::Action { .. } => String::new(),
        ScriptElement::Dialogue { block, .. } => block.spoken_text(),
        ScriptElement::DualDialogue { left, right, .. } => {
            format!("{} {}", left.spoken_text(), right.spoken_text())
        }
    }
}

fn tokenize(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2)
        .map(|w| w.to_lowercase())
        .collect()
}

fn word_overlap_score(query: &[String], target: &[String]) -> f32 {
    if query.is_empty() || target.is_empty() {
        return 0.0;
    }
    let hits = query.iter().filter(|w| target.contains(w)).count();
    let denom = query.len().min(target.len()).max(1) as f32;
    (hits as f32 / denom).min(1.0)
}
