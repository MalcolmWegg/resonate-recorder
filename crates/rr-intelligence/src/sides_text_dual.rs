//! Plain-text exports print dual dialogue as two columns (`JUNE        THEO`). Rewrite those
//! blocks into the `A  //  B` form the sides reader already understands.

use crate::sides_parser::is_character_cue;

/// Rewrite side-by-side dual dialogue blocks in one page of text.
pub fn normalize_side_by_side_dual(page: &str) -> String {
    let lines: Vec<&str> = page.lines().collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut i = 0usize;
    while i < lines.len() {
        let Some((left, right, right_col)) = dual_header(lines[i]) else {
            out.push(lines[i].to_owned());
            i += 1;
            continue;
        };
        let indent = lines[i].len() - lines[i].trim_start().len();
        out.push(format!("{}{left}  //  {right}", " ".repeat(indent)));
        i += 1;
        while i < lines.len() && !lines[i].trim().is_empty() {
            let (a, b) = split_columns(lines[i], right_col);
            out.push(format!("{}{a}  //  {b}", " ".repeat(indent)));
            i += 1;
        }
    }
    out.join("\n")
}

/// `(left cue, right cue, column where the right cue starts)`.
fn dual_header(line: &str) -> Option<(String, String, usize)> {
    let start = line.len() - line.trim_start().len();
    let body = line.trim();
    let gap_at = gap_runs(body, 4).into_iter().next()?;
    let (l, r) = (body[..gap_at.0].trim(), body[gap_at.1..].trim());
    if l.is_empty()
        || r.is_empty()
        || !is_character_cue(l)
        || !is_character_cue(r)
        || body.contains("//")
    {
        return None;
    }
    Some((l.to_owned(), r.to_owned(), start + gap_at.1))
}

/// Split a two-column line at the space run closest to the right column's start.
fn split_columns(line: &str, right_col: usize) -> (String, String) {
    let best = gap_runs(line, 3)
        .into_iter()
        .filter(|(s, _)| !line[..*s].trim().is_empty())
        .min_by_key(|(_, e)| e.abs_diff(right_col));
    match best {
        Some((s, e)) if e.abs_diff(right_col) <= 14 => {
            (line[..s].trim().to_owned(), line[e..].trim().to_owned())
        }
        _ if line.len() - line.trim_start().len() + 6 >= right_col => {
            (String::new(), line.trim().to_owned())
        }
        _ => (line.trim().to_owned(), String::new()),
    }
}

/// `(start, end)` byte ranges of runs of at least `min` spaces.
fn gap_runs(s: &str, min: usize) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut start = None;
    for (i, c) in s.char_indices() {
        match (c == ' ', start) {
            (true, None) => start = Some(i),
            (false, Some(st)) => {
                if i - st >= min {
                    runs.push((st, i));
                }
                start = None;
            }
            _ => {}
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_two_column_dual_dialogue() {
        let page = "          JUNE                        THEO\n    Where are they?               Give them a minute.\n\nAction.";
        let out = normalize_side_by_side_dual(page);
        let mut it = out.lines();
        assert_eq!(it.next().map(str::trim), Some("JUNE  //  THEO"));
        assert_eq!(
            it.next().map(str::trim),
            Some("Where are they?  //  Give them a minute.")
        );
    }

    #[test]
    fn leaves_normal_cues_alone() {
        let page = "                      JUNE\n          Hello there.";
        assert_eq!(normalize_side_by_side_dual(page), page);
    }
}
