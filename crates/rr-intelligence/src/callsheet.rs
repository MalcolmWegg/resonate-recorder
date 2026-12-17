//! Daily Call Sheet CSV & text importer (`SIDES_INTEGRATION.md` §1):
//! extracts Shoot Order (scene list) and Cast List (`Character -> Actor`) to pre-populate
//! Scene quick-pickers and suggest Lav track names.

use crate::sides_model::{CallSheetData, CastEntry, TrackNameSuggestion};

/// Parse a Call Sheet CSV (supports flexible `Scene`/`Shoot Order` and `Character`/`Actor` columns).
pub fn parse_callsheet_csv(csv_text: &str) -> CallSheetData {
    let mut data = CallSheetData::default();
    let lines: Vec<&str> = csv_text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return data;
    }

    let mut mode = CsvSection::Auto;
    let mut header_cols: Vec<String> = Vec::new();

    for line in lines {
        let low = line.to_lowercase();
        if low.starts_with("date:") || low.starts_with("shoot date") {
            let val = line
                .split_once(':')
                .or_else(|| line.split_once(','))
                .map(|(_, v)| v.trim().trim_matches('"').to_owned());
            if let Some(v) = val {
                if !v.is_empty() {
                    data.shoot_date = Some(v);
                }
            }
            continue;
        }

        let cols = split_csv_row(line);
        let lower_cols: Vec<String> = cols.iter().map(|c| c.to_lowercase()).collect();

        if lower_cols.iter().any(|c| c.contains("character"))
            && lower_cols
                .iter()
                .any(|c| c.contains("actor") || c.contains("talent"))
        {
            mode = CsvSection::Cast;
            header_cols = lower_cols;
            continue;
        }
        if lower_cols
            .iter()
            .any(|c| c == "scene" || c.contains("scene"))
            && !lower_cols.iter().any(|c| c.contains("character"))
        {
            mode = CsvSection::Scenes;
            header_cols = lower_cols;
            continue;
        }

        match mode {
            CsvSection::Cast => {
                if let Some(entry) = parse_cast_row(&cols, &header_cols) {
                    if !data
                        .cast
                        .iter()
                        .any(|c| c.character.eq_ignore_ascii_case(&entry.character))
                    {
                        data.cast.push(entry);
                    }
                }
            }
            CsvSection::Scenes => {
                if let Some(sc) = extract_col(&cols, &header_cols, &["scene"]) {
                    push_unique_scene(&mut data.shoot_order, sc);
                }
            }
            CsvSection::Auto => {
                if let Some(rest) = strip_prefix_ci(line, "SHOOT ORDER:") {
                    for sc in rest.split([',', ' ', ';']) {
                        push_unique_scene(&mut data.shoot_order, sc);
                    }
                } else if cols.len() >= 2 && cols[0].chars().all(|c| c.is_ascii_alphanumeric()) {
                    // Fallback `Character, Actor` two-column format.
                    let character = cols[0].trim().to_uppercase();
                    let actor = cols[1].trim().to_owned();
                    if !character.is_empty() && !actor.is_empty() {
                        data.cast.push(CastEntry {
                            cast_number: None,
                            character,
                            actor,
                            call_time: cols.get(2).cloned().filter(|s| !s.is_empty()),
                        });
                    }
                }
            }
        }
    }

    data
}

/// Suggest clean cart Lav track names starting at `first_lav_channel` (e.g., `CH 05`).
pub fn suggest_lav_tracks(
    callsheet: &CallSheetData,
    first_lav_channel: u16,
) -> Vec<TrackNameSuggestion> {
    callsheet
        .cast
        .iter()
        .enumerate()
        .map(|(i, cast)| {
            let short_char = cast
                .character
                .split_whitespace()
                .next()
                .unwrap_or(&cast.character)
                .to_uppercase();
            TrackNameSuggestion {
                channel_number: first_lav_channel + i as u16,
                character: cast.character.clone(),
                actor: cast.actor.clone(),
                suggested_track_name: format!("LAV {short_char}"),
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CsvSection {
    Auto,
    Scenes,
    Cast,
}

fn parse_cast_row(cols: &[String], headers: &[String]) -> Option<CastEntry> {
    let character = extract_col(cols, headers, &["character", "role"])?;
    let actor = extract_col(cols, headers, &["actor", "talent", "name"])?;
    let cast_number = extract_col(cols, headers, &["cast", "#", "id"])
        .and_then(|s| s.trim_matches('#').parse::<u16>().ok());
    let call_time = extract_col(cols, headers, &["call", "time"]).map(ToOwned::to_owned);
    Some(CastEntry {
        cast_number,
        character: character.to_uppercase(),
        actor: actor.to_owned(),
        call_time,
    })
}

fn extract_col<'a>(cols: &'a [String], headers: &[String], keys: &[&str]) -> Option<&'a str> {
    for (idx, h) in headers.iter().enumerate() {
        if keys.iter().any(|k| h.contains(k)) {
            if let Some(val) = cols.get(idx) {
                let t = val.trim();
                if !t.is_empty() {
                    return Some(t);
                }
            }
        }
    }
    None
}

fn push_unique_scene(list: &mut Vec<String>, raw: &str) {
    let clean = raw.trim().trim_matches('"').to_uppercase();
    if !clean.is_empty() && !list.contains(&clean) {
        list.push(clean);
    }
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

fn split_csv_row(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in line.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                out.push(cur.trim().to_owned());
                cur.clear();
            }
            other => cur.push(other),
        }
    }
    out.push(cur.trim().to_owned());
    out
}
