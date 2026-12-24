//! Line building and screenplay-column rendering for positioned PDF glyphs.

use crate::sides_parser::{is_scene_number, is_slug};

/// One visible glyph in page space (points, y grows upward).
#[derive(Debug, Clone, Copy)]
pub struct Glyph {
    pub x: f64,
    pub y: f64,
    pub adv: f64,
    pub size: f64,
    pub ch: char,
}

#[derive(Debug, Clone)]
pub struct Span {
    pub x: f64,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Line {
    pub y: f64,
    pub spans: Vec<Span>,
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.retain(|x| x.is_finite());
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some(v[v.len() / 2])
}

/// Character pitch of the page's (monospaced) script font, measured from the spacing of
/// neighbouring glyphs on the same baseline (font width tables are not always reliable).
pub fn char_width(glyphs: &[Glyph]) -> f64 {
    let mut sorted = glyphs.to_vec();
    sorted.sort_by(|a, b| b.y.total_cmp(&a.y).then(a.x.total_cmp(&b.x)));
    let pitches: Vec<f64> = sorted
        .windows(2)
        .filter(|w| (w[0].y - w[1].y).abs() < 0.5)
        .map(|w| w[1].x - w[0].x)
        .filter(|dx| *dx > 0.5 && sorted.first().is_some_and(|g| *dx < g.size.max(4.0) * 1.5))
        .collect();
    let fallback = median(glyphs.iter().map(|g| g.size * 0.6).collect()).unwrap_or(7.2);
    median(pitches).unwrap_or(fallback).max(1.0)
}

/// Group glyphs into baseline rows, then into spans split at wide gaps.
pub fn build_lines(glyphs: &[Glyph]) -> Vec<Line> {
    if glyphs.is_empty() {
        return Vec::new();
    }
    let cw = char_width(glyphs);
    let mut sorted = glyphs.to_vec();
    sorted.sort_by(|a, b| b.y.total_cmp(&a.y).then(a.x.total_cmp(&b.x)));

    let mut rows: Vec<Vec<Glyph>> = Vec::new();
    for g in sorted {
        let tol = (g.size * 0.35).max(1.0);
        match rows.last_mut() {
            Some(row) if row.first().is_some_and(|f| (f.y - g.y).abs() < tol) => row.push(g),
            _ => rows.push(vec![g]),
        }
    }

    rows.into_iter()
        .map(|mut row| {
            row.sort_by(|a, b| a.x.total_cmp(&b.x));
            let y = row.first().map_or(0.0, |g| g.y);
            let mut spans: Vec<Span> = Vec::new();
            let mut prev_end: Option<f64> = None;
            for g in row {
                let gap = prev_end.map_or(f64::MAX, |end| g.x - end);
                if gap > 2.0 * cw {
                    spans.push(Span {
                        x: g.x,
                        text: g.ch.to_string(),
                    });
                } else if let Some(span) = spans.last_mut() {
                    if gap > 0.3 * cw {
                        span.text.push(' ');
                    }
                    span.text.push(g.ch);
                }
                prev_end = Some(g.x + cw);
            }
            Line { y, spans }
        })
        .filter(|l| !l.spans.is_empty())
        .collect()
}

fn is_marker(text: &str) -> bool {
    text == "*" || is_scene_number(text)
}

/// Spans carrying the line's real text, without gutter scene numbers or `*` marks.
fn body_spans(line: &Line) -> (Option<&Span>, &[Span], Option<&Span>) {
    let mut spans: &[Span] = &line.spans;
    let mut lead = None;
    let mut trail = None;
    // A name that is a number, with a revision mark behind it, is no scene number.
    let only_mark = spans.len() == 2 && spans[1].text == "*";
    if spans.len() >= 2 && !only_mark && is_scene_number(&spans[0].text) {
        lead = spans.first();
        spans = &spans[1..];
    }
    if spans.len() >= 2 {
        if let Some(last) = spans.last().filter(|s| is_marker(&s.text)) {
            trail = Some(last);
            spans = &spans[..spans.len() - 1];
        }
    }
    (lead, spans, trail)
}

fn is_cue_text(t: &str) -> bool {
    let base = t.split('(').next().unwrap_or(t).trim();
    !base.is_empty()
        && base.len() <= 36
        && base.chars().any(|c| c.is_ascii_alphabetic())
        && !base.chars().any(|c| c.is_lowercase())
}

/// Render rows as screenplay-indented text, or `None` when the page is not a script page.
pub fn render_page(lines: &[Line], cw: f64) -> Option<String> {
    if lines.is_empty() {
        return None;
    }
    let action_x = action_margin(lines, cw);
    let col = |x: f64| ((x - action_x) / cw).round().max(0.0) as usize;
    let steps: Vec<f64> = lines
        .windows(2)
        .map(|w| w[0].y - w[1].y)
        .filter(|d| *d > 0.5)
        .collect();
    if is_table(lines) {
        return None;
    }
    let line_h = median(steps).unwrap_or(cw * 2.0);

    let mut out: Vec<(usize, String)> = Vec::new();
    let mut dual_split: Option<f64> = None;
    let mut prev_y: Option<f64> = None;
    for (i, line) in lines.iter().enumerate() {
        if prev_y.is_some_and(|py| py - line.y > line_h * 1.6) {
            out.push((0, String::new()));
            dual_split = None;
        }
        prev_y = Some(line.y);
        let (lead, body, trail) = body_spans(line);
        let Some(first) = body.first() else { continue };
        let indent = col(first.x);
        let mut text = String::new();
        if let Some(l) = lead {
            text.push_str(&l.text);
            text.push(' ');
        }
        if body.len() >= 2 && indent >= 5 {
            let split = (first.x + body[1].x) / 2.0;
            if is_cue_text(&first.text)
                && is_cue_text(&body[1].text)
                && has_two_columns(&lines[i + 1..], split)
            {
                dual_split = Some(split);
            }
        }
        if body.len() >= 2 && dual_split.is_some() {
            text.push_str(&first.text);
            text.push_str("  //  ");
            let rest: Vec<&str> = body[1..].iter().map(|s| s.text.as_str()).collect();
            text.push_str(&rest.join(" "));
        } else if body.len() == 1 && dual_split.is_some_and(|s| first.x >= s) {
            text.push_str("//  ");
            text.push_str(&first.text);
        } else {
            let all: Vec<&str> = body.iter().map(|s| s.text.as_str()).collect();
            text.push_str(&all.join("  "));
        }
        if let Some(t) = trail {
            text.push(' ');
            text.push_str(&t.text);
        }
        out.push((indent, text));
    }

    if !looks_like_script(&out) {
        return None;
    }
    let rendered: Vec<String> = out
        .into_iter()
        .map(|(indent, text)| format!("{}{}", " ".repeat(indent), text))
        .collect();
    Some(rendered.join("\n"))
}

/// Two speakers side by side talk in two columns; two titles on one row do not.
fn has_two_columns(below: &[Line], split: f64) -> bool {
    below.iter().take(2).any(|l| {
        let (_, body, _) = body_spans(l);
        body.first().is_some_and(|s| s.x < split) && body.iter().any(|s| s.x >= split)
    })
}

/// Call sheets, crew lists and schedules: more rows than a script page holds, or most rows
/// in several columns.
fn is_table(lines: &[Line]) -> bool {
    const SCRIPT_ROWS: usize = 62;
    let wide = lines.iter().filter(|l| body_spans(l).1.len() >= 3).count();
    lines.len() > SCRIPT_ROWS || (lines.len() >= 12 && wide * 4 >= lines.len())
}

/// Most common start of long body text: the action margin. Headers and footers have their own.
fn action_margin(lines: &[Line], cw: f64) -> f64 {
    let top = lines.first().map_or(0.0, |l| l.y);
    let bottom = lines.last().map_or(0.0, |l| l.y);
    let starts: Vec<f64> = lines
        .iter()
        .filter(|l| top - l.y >= cw * 5.5 && l.y - bottom >= cw * 2.0)
        .filter_map(|l| {
            let (_, body, _) = body_spans(l);
            // Dialogue is at most ~35 characters wide; longer rows are action or headings.
            body.first()
                .filter(|s| body.len() == 1 && s.text.chars().count() >= 40)
                .map(|s| s.x)
        })
        .collect();
    if starts.is_empty() {
        // A page of dialogue only: assume the standard 1.5in margin at this page's scale.
        return 108.0 * cw / 7.2;
    }
    let mut best = (0usize, f64::MAX);
    for &x in &starts {
        let n = starts.iter().filter(|&&o| (o - x).abs() < cw * 0.5).count();
        if n > best.0 || (n == best.0 && x < best.1) {
            best = (n, x);
        }
    }
    if best.0 == 0 {
        0.0
    } else {
        best.1
    }
}

/// A screenplay page has a scene heading, a cue followed by dialogue, or action prose.
fn looks_like_script(out: &[(usize, String)]) -> bool {
    /// More headings than this on a page where nobody speaks: a list of scenes.
    const MOST_HEADINGS: usize = 7;
    let headings = out
        .iter()
        .filter(|(_, t)| t.split_whitespace().take(2).any(is_slug))
        .count();
    let cue = out.windows(2).any(|w| {
        (15..=32).contains(&w[0].0)
            && is_cue_text(&w[0].1)
            && !w[1].1.is_empty()
            && (6..=18).contains(&w[1].0)
    });
    if headings > MOST_HEADINGS && !cue {
        return false;
    }
    let prose = out
        .iter()
        .filter(|(i, t)| *i == 0 && t.chars().count() >= 40 && t.chars().any(|c| c.is_lowercase()))
        .count();
    headings > 0 || cue || prose >= 4
}
