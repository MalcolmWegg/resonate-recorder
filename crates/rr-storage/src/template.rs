//! Scene steppers and the default path of a take (`MIXER_JUDGMENT.md` §1 & §3, Q1–Q3).

/// Default film cart path template (`MIXER_JUDGMENT.md` §1).
pub const DEFAULT_PATH_TEMPLATE: &str = "{PROJECT}/{ROLL}/{SCENE}_{TAKE}.WAV";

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
