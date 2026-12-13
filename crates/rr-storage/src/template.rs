//! Deterministic filename/folder template renderer, collision resolver, `_PARTn` auto-split
//! naming, and alphanumeric film Scene steppers (`MIXER_JUDGMENT.md` §1 & §3, Q1–Q3).

use std::path::{Path, PathBuf};

use rr_bwf::{format_roll, format_take, resolve_collision, sanitize_component};
use serde::{Deserialize, Serialize};

/// Default film cart path template (`MIXER_JUDGMENT.md` §1).
pub const DEFAULT_PATH_TEMPLATE: &str = "{PROJECT}/{ROLL}/{SCENE}_{TAKE}.WAV";

/// Template expansion variables (`SPEC.md` §2.2.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateContext {
    pub project: String,
    pub roll: String,
    pub scene: String,
    pub take: u32,
    pub wild_track: bool,
    pub part_number: Option<u32>,
    pub mono_track: Option<u16>,
    pub date: String,
    pub time: String,
    pub sample_rate: u32,
    pub bit_depth: u16,
    pub channel_count: u16,
    pub timecode: String,
}

impl TemplateContext {
    /// Create a film-standard context with `S001` roll and `T01` take defaults.
    pub fn film_default(project: impl Into<String>, scene: impl Into<String>, take: u32) -> Self {
        Self {
            project: project.into(),
            roll: format_roll(1),
            scene: scene.into(),
            take: take.max(1),
            wild_track: false,
            part_number: None,
            mono_track: None,
            date: "2026-01-01".into(),
            time: "000000".into(),
            sample_rate: 48_000,
            bit_depth: 24,
            channel_count: 64,
            timecode: "00000000".into(),
        }
    }
}

/// Render a relative path under `root` from `template` with Windows-safe sanitization and
/// automatic collision resolution (`_01`, `_02` — never overwrites existing takes).
pub fn render_take_path(root: &Path, template: &str, ctx: &TemplateContext) -> PathBuf {
    let take_str = format_take(ctx.take);
    let effective_take = if ctx.wild_track {
        format!("WILD_{take_str}")
    } else {
        take_str
    };
    let tc_clean = ctx.timecode.replace([':', ';'], "");

    let mut expanded = template
        .replace("{PROJECT}", &sanitize_component(&ctx.project))
        .replace("{ROLL}", &sanitize_component(&ctx.roll))
        .replace("{SCENE}", &sanitize_component(&ctx.scene))
        .replace("{TAKE}", &sanitize_component(&effective_take))
        .replace("{DATE}", &sanitize_component(&ctx.date))
        .replace("{TIME}", &sanitize_component(&ctx.time))
        .replace("{SAMPLE_RATE}", &ctx.sample_rate.to_string())
        .replace("{BIT_DEPTH}", &ctx.bit_depth.to_string())
        .replace("{CHANNEL_COUNT}", &ctx.channel_count.to_string())
        .replace("{TIMECODE}", &sanitize_component(&tc_clean));

    // Append optional `_PART2` / `_T01` suffixes before `.WAV` extension
    let mut suffix = String::new();
    if let Some(part) = ctx.part_number {
        if part >= 2 {
            suffix.push_str(&format!("_PART{part}"));
        }
    }
    if let Some(ch) = ctx.mono_track {
        suffix.push_str(&format!("_T{ch:02}"));
    }
    if !suffix.is_empty() {
        if let Some(dot) = expanded.rfind('.') {
            expanded.insert_str(dot, &suffix);
        } else {
            expanded.push_str(&suffix);
        }
    }

    let mut path = root.to_path_buf();
    for segment in expanded.split(['/', '\\']) {
        if segment.is_empty() || segment == "." || segment == ".." {
            continue;
        }
        path.push(segment);
    }
    resolve_collision(&path)
}

/// Derive a `_PART{n}` continuation path from an existing base take path (`n >= 2`).
pub fn part_continuation_path(base_path: &Path, part_number: u32) -> PathBuf {
    let parent = base_path.parent().unwrap_or_else(|| Path::new(""));
    let stem = base_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("TAKE");
    let clean_stem = strip_existing_part_suffix(stem);
    let ext = base_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("WAV");
    resolve_collision(&parent.join(format!("{clean_stem}_PART{part_number}.{ext}")))
}

fn strip_existing_part_suffix(stem: &str) -> &str {
    if let Some(idx) = stem.rfind("_PART") {
        let digits = &stem[idx + 5..];
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            return &stem[..idx];
        }
    }
    stem
}

/// Alphanumeric film Scene `+Letter` stepper (`12 -> 12A`, `12A -> 12B`, `12Z -> 12AA`).
pub fn scene_step_letter(scene: &str) -> String {
    let trimmed = scene.trim();
    if trimmed.is_empty() {
        return "1A".into();
    }
    let split_idx = trimmed
        .rfind(|c: char| !c.is_ascii_alphabetic())
        .map(|i| i + 1)
        .unwrap_or(0);
    let (prefix, letters) = trimmed.split_at(split_idx);
    if letters.is_empty() {
        return format!("{prefix}A");
    }
    let next_letters = increment_letters(&letters.to_ascii_uppercase());
    format!("{prefix}{next_letters}")
}

/// Alphanumeric film Scene `+Number` stepper (`12B -> 13`, `12 -> 13`, `A12B -> A13`).
pub fn scene_step_number(scene: &str) -> String {
    let trimmed = scene.trim();
    if trimmed.is_empty() {
        return "1".into();
    }
    let without_trailing_alpha = trimmed.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let num_start = without_trailing_alpha
        .rfind(|c: char| !c.is_ascii_digit())
        .map(|i| i + 1)
        .unwrap_or(0);
    let (head, num_str) = without_trailing_alpha.split_at(num_start);
    if let Ok(n) = num_str.parse::<u64>() {
        format!("{head}{}", n.saturating_add(1))
    } else {
        format!("{trimmed}1")
    }
}

fn increment_letters(s: &str) -> String {
    let mut bytes: Vec<u8> = s.bytes().collect();
    let mut carry = true;
    for b in bytes.iter_mut().rev() {
        if !carry {
            break;
        }
        if *b >= b'Z' {
            *b = b'A';
        } else {
            *b += 1;
            carry = false;
        }
    }
    if carry {
        bytes.insert(0, b'A');
    }
    String::from_utf8(bytes).unwrap_or_else(|_| "A".into())
}
