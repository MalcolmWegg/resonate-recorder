//! Data model for Production Sides, Final Draft `.fdx`, Call Sheets, Dual Dialogue (Q51),
//! Pinned Script Sound Cues (Q52), and Line-to-Take playback links (`SIDES_INTEGRATION.md`).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Industry-standard screenplay revision page colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RevisionColor {
    #[default]
    White,
    Blue,
    Pink,
    Yellow,
    Green,
    Goldenrod,
    Buff,
    Salmon,
    Cherry,
}

impl RevisionColor {
    /// Parse a revision color name from a screenplay header or `.fdx` metadata.
    pub fn from_header_text(line: &str) -> Option<Self> {
        let up = line.to_uppercase();
        if up.contains("GOLDENROD") {
            Some(Self::Goldenrod)
        } else if up.contains("CHERRY") {
            Some(Self::Cherry)
        } else if up.contains("SALMON") {
            Some(Self::Salmon)
        } else if up.contains("YELLOW") {
            Some(Self::Yellow)
        } else if up.contains("GREEN") {
            Some(Self::Green)
        } else if up.contains("PINK") {
            Some(Self::Pink)
        } else if up.contains("BLUE") {
            Some(Self::Blue)
        } else if up.contains("BUFF") {
            Some(Self::Buff)
        } else if up.contains("WHITE") {
            Some(Self::White)
        } else {
            None
        }
    }
}

/// Clickable take badge linked to a specific dialogue line after background indexing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineTakeBadge {
    pub take_id: String,
    pub roll: String,
    pub scene: String,
    pub take_label: String,
    pub timecode: String,
    pub offset_sec: f64,
    pub match_score: f32,
}

/// Single character dialogue block (used standalone or inside Q51 `DualDialogue`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DialogueBlock {
    pub character: String,
    pub parenthetical: Option<String>,
    pub lines: Vec<String>,
    pub revised: bool,
    pub take_links: Vec<LineTakeBadge>,
}

impl DialogueBlock {
    /// Combined spoken text for fuzzy live auto-follow & post-record take alignment.
    pub fn spoken_text(&self) -> String {
        self.lines.join(" ")
    }
}

/// Typed screenplay element inside a `SidesScene`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScriptElement {
    Action {
        id: String,
        text: String,
        revised: bool,
    },
    Dialogue {
        id: String,
        block: DialogueBlock,
    },
    /// Q51: Side-by-side simultaneous Dual Dialogue rendered in both actors' Lav colors.
    DualDialogue {
        id: String,
        left: DialogueBlock,
        right: DialogueBlock,
        revised: bool,
    },
}

impl ScriptElement {
    pub fn id(&self) -> &str {
        match self {
            Self::Action { id, .. } | Self::Dialogue { id, .. } | Self::DualDialogue { id, .. } => {
                id
            }
        }
    }

    pub fn characters(&self) -> Vec<&str> {
        match self {
            Self::Action { .. } => Vec::new(),
            Self::Dialogue { block, .. } => vec![block.character.as_str()],
            Self::DualDialogue { left, right, .. } => {
                vec![left.character.as_str(), right.character.as_str()]
            }
        }
    }
}

/// Parsed production scene containing ordered screenplay elements.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SidesScene {
    pub scene_number: String,
    pub heading: String,
    pub revised: bool,
    pub elements: Vec<ScriptElement>,
}

/// Complete imported Production Sides / Final Draft script document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SidesDocument {
    pub title: String,
    pub revision_color: RevisionColor,
    pub two_up_detected: bool,
    pub watermarks_stripped: usize,
    pub raw_pdf_available: bool,
    pub scenes: Vec<SidesScene>,
}

impl SidesDocument {
    /// Find a scene by exact or normalized scene number (e.g., `"42A"` matches `"42a"`).
    pub fn find_scene(&self, scene_number: &str) -> Option<&SidesScene> {
        let target = normalize_scene_key(scene_number);
        self.scenes
            .iter()
            .find(|s| normalize_scene_key(&s.scene_number) == target)
    }

    /// Mutable lookup by normalized scene number.
    pub fn find_scene_mut(&mut self, scene_number: &str) -> Option<&mut SidesScene> {
        let target = normalize_scene_key(scene_number);
        self.scenes
            .iter_mut()
            .find(|s| normalize_scene_key(&s.scene_number) == target)
    }

    /// Unique sorted list of all speaking character names in this document.
    pub fn all_characters(&self) -> Vec<String> {
        let mut names = Vec::new();
        for scene in &self.scenes {
            for elem in &scene.elements {
                for ch in elem.characters() {
                    let norm = ch.trim().to_uppercase();
                    if !norm.is_empty() && !names.contains(&norm) {
                        names.push(norm);
                    }
                }
            }
        }
        names
    }
}

/// Normalize scene numbers for auto-scene jump (`"042A"` == `"42A"`).
pub fn normalize_scene_key(raw: &str) -> String {
    let trimmed = raw.trim().to_uppercase();
    let trimmed = trimmed
        .strip_prefix("SC ")
        .or_else(|| trimmed.strip_prefix("SCENE "))
        .unwrap_or(&trimmed)
        .trim();
    let stripped = trimmed.trim_start_matches('0');
    if stripped.is_empty() {
        trimmed.to_owned()
    } else {
        stripped.to_owned()
    }
}

/// Q52: Pinned colored Sound / Boom Cue attached to a specific script element.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedScriptCue {
    pub id: String,
    pub scene_number: String,
    pub element_id: String,
    pub text: String,
    /// Hex color string (e.g., `"#FFB000"` or `"#00E5FF"`).
    pub color: String,
    pub author: String,
}

/// Track color & channel binding for a character in the Sides panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackBinding {
    pub track_index: usize,
    pub channel_number: u16,
    pub track_name: String,
    pub color_hex: String,
}

/// Map from normalized uppercase Character name -> assigned Lav/Boom track.
pub type CharacterTrackMap = HashMap<String, TrackBinding>;

/// Single cast member extracted from a daily Call Sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastEntry {
    pub cast_number: Option<u16>,
    pub character: String,
    pub actor: String,
    pub call_time: Option<String>,
}

/// Parsed daily Call Sheet shoot order and cast list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CallSheetData {
    pub shoot_date: Option<String>,
    pub shoot_order: Vec<String>,
    pub cast: Vec<CastEntry>,
}

/// Suggested Lav track name assignment derived from a Call Sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackNameSuggestion {
    pub channel_number: u16,
    pub character: String,
    pub actor: String,
    pub suggested_track_name: String,
}
