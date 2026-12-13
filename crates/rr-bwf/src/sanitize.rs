//! Windows filename sanitization, `\\?\` extended path handling, and take path templates.

use std::path::{Path, PathBuf};

/// Reserved Windows DOS device names (case-insensitive).
const WINDOWS_RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Path-length threshold at which Windows `\\?\` extended prefix is applied (`MAX_PATH = 260`).
pub const WINDOWS_EXTENDED_PATH_THRESHOLD: usize = 240;

/// Format a Sound Roll number using film default `S001`, `S002`, ... (`Q2`).
pub fn format_roll(roll_number: u32) -> String {
    format!("S{roll_number:03}")
}

/// Format a Take number using 2-digit zero-padding `T01`..`T99`, `T100` (`Q1`).
pub fn format_take(take_number: u32) -> String {
    format!("T{take_number:02}")
}

/// Sanitize a single path component (project, roll, scene, take) so it is always valid on Windows & POSIX.
pub fn sanitize_component(raw: &str) -> String {
    let mut cleaned: String = raw
        .chars()
        .map(|c| match c {
            ':' | '/' | '\\' | '?' | '*' | '"' | '<' | '>' | '|' => '_',
            c if (c as u32) < 0x20 => '_',
            c => c,
        })
        .collect();

    while cleaned.ends_with([' ', '.']) {
        cleaned.pop();
    }
    let trimmed = cleaned.trim_start();
    if trimmed.is_empty() {
        return "_".to_owned();
    }

    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    if is_windows_reserved(stem) {
        return format!("_{trimmed}");
    }
    trimmed.to_owned()
}

/// Returns `true` if `name` matches a reserved Windows device filename (case-insensitive).
pub fn is_windows_reserved(name: &str) -> bool {
    WINDOWS_RESERVED
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved))
}

/// Apply the Windows `\\?\` (or `\\?\UNC\`) extended-length prefix to an absolute Windows path string.
pub fn format_extended_windows_path_str(raw: &str) -> String {
    if raw.len() < WINDOWS_EXTENDED_PATH_THRESHOLD || raw.starts_with(r"\\?\") {
        return raw.to_owned();
    }
    if let Some(unc) = raw.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{unc}")
    } else if raw.as_bytes().get(1) == Some(&b':') {
        format!(r"\\?\{raw}")
    } else {
        raw.to_owned()
    }
}

/// Return a Windows extended-length path (`\\?\...`) on Windows when approaching `MAX_PATH`; no-op on POSIX.
pub fn extended_windows_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(s) = path.to_str() {
            return PathBuf::from(format_extended_windows_path_str(s));
        }
    }
    path.to_path_buf()
}

/// Parameters for generating a canonical Resonate Recorder take file path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakePathParams<'a> {
    pub project: &'a str,
    pub roll: &'a str,
    pub scene: &'a str,
    pub take: &'a str,
    pub wild_track: bool,
    pub false_take: bool,
    /// Optional 1-based channel index for Monophonic ISO mode (`_T01.._T64`).
    pub mono_track: Option<u16>,
}

/// Build `{base}/{PROJECT}/{ROLL}/[FalseTakes/]{SCENE}[_WILD]_{TAKE}[_T{NN}][_FALSE].WAV`.
pub fn build_take_path(base_dir: &Path, params: &TakePathParams<'_>) -> PathBuf {
    let project = sanitize_component(params.project);
    let roll = sanitize_component(params.roll);
    let scene = sanitize_component(params.scene);
    let take_raw = sanitize_component(params.take);
    let take_part = if take_raw.starts_with('T') || take_raw.starts_with('t') {
        take_raw
    } else {
        format!("T{take_raw}")
    };

    let mut stem = scene;
    if params.wild_track {
        stem.push_str("_WILD");
    }
    stem.push('_');
    stem.push_str(&take_part);
    if let Some(ch) = params.mono_track {
        stem.push_str(&format!("_T{ch:02}"));
    }
    if params.false_take {
        stem.push_str("_FALSE");
    }

    let mut dir = base_dir.join(project).join(roll);
    if params.false_take {
        dir = dir.join("FalseTakes");
    }
    dir.join(format!("{stem}.WAV"))
}

/// Resolve filename collisions by appending `_01`, `_02`, ... before `.WAV` (never overwrites).
pub fn resolve_collision(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "TAKE".to_owned());
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_else(|| "WAV".to_owned());

    for n in 1u32..=9999 {
        let candidate = parent.join(format!("{stem}_{n:02}.{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem}_overflow.{ext}"))
}
