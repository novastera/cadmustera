//! Where text is on a page: groups positioned spans into lines, and finds the
//! lines a text was made of. Knows nothing about PDF.

/// Axis-aligned box, y pointing up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    /// From an origin and a possibly negative size.
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            x0: x.min(x + w),
            y0: y.min(y + h),
            x1: x.max(x + w),
            y1: y.max(y + h),
        }
    }

    pub fn width(&self) -> f32 {
        self.x1 - self.x0
    }

    pub fn height(&self) -> f32 {
        self.y1 - self.y0
    }

    pub fn union(&self, o: &Self) -> Self {
        Self {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }

    /// Room between two boxes, 0 when they touch or overlap.
    fn distance(&self, o: &Self) -> f32 {
        let dx = (o.x0 - self.x1).max(self.x0 - o.x1).max(0.0);
        let dy = (o.y0 - self.y1).max(self.y0 - o.y1).max(0.0);
        dx + dy
    }

    fn finite(&self) -> bool {
        [self.x0, self.y0, self.x1, self.y1]
            .iter()
            .all(|v| v.is_finite())
    }
}

/// The box around all of `rects`.
pub(crate) fn around(rects: impl IntoIterator<Item = Rect>) -> Option<Rect> {
    rects.into_iter().reduce(|a, b| a.union(&b))
}

/// A run of text in one style.
#[derive(Debug, Clone)]
pub(crate) struct Span {
    pub text: String,
    pub rect: Rect,
    pub size: f32,
    pub mono: bool,
}

/// Part of a printed line, without gaps as wide as those between columns.
#[derive(Debug)]
pub(crate) struct Line {
    /// Lines at the same height share this number; it grows down the page.
    pub row: usize,
    /// In logical order, with single spaces.
    pub text: String,
    pub rect: Rect,
    /// The spans of a line that is all in a monospaced font, left to right.
    pub mono: Option<Vec<Span>>,
}

/// Lines of a page, top to bottom, left to right.
pub(crate) fn lines(spans: Vec<Span>) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    for (row, mut spans) in rows(spans).into_iter().enumerate() {
        spans.sort_by(|a, b| a.rect.x0.total_cmp(&b.rect.x0));
        let mut parts: Vec<(Rect, Vec<Span>)> = Vec::new();
        for s in spans {
            let blank = s.text.trim().is_empty();
            match parts.last_mut() {
                // Spaces separate words, but take no room: they may lie between columns.
                Some((_, part)) if blank => part.push(s),
                Some((r, part)) if s.rect.x0 - r.x1 < 0.8 * s.size => {
                    *r = r.union(&s.rect);
                    part.push(s);
                }
                _ if blank => {}
                _ => parts.push((s.rect, vec![s])),
            }
        }
        out.extend(parts.into_iter().map(|(rect, mut spans)| {
            let mono = spans.iter().all(|s| s.mono || s.text.trim().is_empty());
            Line {
                row,
                rect,
                mono: mono.then(|| spans.clone()),
                text: line_text(&mut spans),
            }
        }));
    }
    out
}

/// Groups spans at the same height, top to bottom.
fn rows(mut spans: Vec<Span>) -> Vec<Vec<Span>> {
    spans.retain(|s| s.rect.finite() && s.size.is_finite());
    spans.sort_by(|a, b| b.rect.y1.total_cmp(&a.rect.y1));
    let mut rows: Vec<(Rect, Vec<Span>)> = Vec::new();
    for s in spans {
        // Compared with the tallest span of the row, not the whole row, so
        // staggered columns do not chain into one row.
        let level_with = |r: &Rect| {
            let overlap = r.y1.min(s.rect.y1) - r.y0.max(s.rect.y0);
            overlap > 0.5 * r.height().min(s.rect.height()).max(0.1)
        };
        // Text above or below another is on another row, even when a taller span
        // of the next column overlaps both.
        let is_free = |row: &[Span]| {
            !row.iter().any(|o| {
                let overlap = o.rect.x1.min(s.rect.x1) - o.rect.x0.max(s.rect.x0);
                overlap > 0.5 * o.rect.width().min(s.rect.width()).max(0.1) && !level_with(&o.rect)
            })
        };
        let found = rows
            .iter_mut()
            .rev()
            .take(12)
            .find(|(r, row)| level_with(r) && is_free(row));
        match found {
            Some((r, row)) => {
                if s.rect.height() > r.height() {
                    *r = s.rect;
                }
                row.push(s);
            }
            None => rows.push((s.rect, vec![s])),
        }
    }
    rows.into_iter().map(|(_, l)| l).collect()
}

/// Text of one line, in logical order.
fn line_text(spans: &mut [Span]) -> String {
    let count = |f: fn(char) -> bool| -> usize {
        spans
            .iter()
            .flat_map(|s| s.text.chars())
            .filter(|c| f(*c))
            .count()
    };
    let rtl = count(is_rtl) > count(|c| c.is_alphabetic() && !is_rtl(c));
    if rtl {
        // Right to left, except runs of Latin words or numbers.
        // ponytail: not the full Unicode BiDi algorithm. It only has to resemble the
        // text it is compared with, see `assign`.
        spans.reverse();
        let is_ltr =
            |s: &Span| s.text.chars().any(char::is_alphanumeric) && !s.text.chars().any(is_rtl);
        let mut i = 0;
        while i < spans.len() {
            if !is_ltr(&spans[i]) {
                i += 1;
                continue;
            }
            let mut end = i + 1;
            for (j, s) in spans.iter().enumerate().skip(i + 1) {
                if is_ltr(s) {
                    end = j + 1;
                } else if !s.text.trim().is_empty() {
                    break;
                }
            }
            spans[i..end].reverse();
            i = end;
        }
    }
    let mut text = String::new();
    let mut prev: Option<&Span> = None;
    for s in spans.iter() {
        if let Some(p) = prev {
            let gap = (s.rect.x0 - p.rect.x1).max(p.rect.x0 - s.rect.x1);
            let wide = if text.ends_with(is_cjk) || s.text.starts_with(is_cjk) {
                1.0
            } else {
                0.2
            };
            if gap > wide * s.size.max(p.size) && !text.ends_with(' ') && !s.text.starts_with(' ') {
                text.push(' ');
            }
        }
        text.push_str(&s.text);
        prev = Some(s);
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn is_rtl(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFE)
}

/// Scripts written without spaces between words.
fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

/// For each line, which of `texts` it is part of. `texts` are what a parser made of
/// the same page, in any order: joined into paragraphs, cut into cells, without
/// spaces or markers that the line has.
pub(crate) fn assign(lines: &[Line], texts: &[String]) -> Vec<Option<usize>> {
    let squash = |text: &str| -> String { text.chars().filter(|c| !c.is_whitespace()).collect() };
    let mut all = String::new();
    let mut ends = Vec::with_capacity(texts.len());
    for text in texts {
        all += &squash(text);
        all.push('\n');
        ends.push(all.len());
    }
    // Room left in each text: a word that occurs in several belongs to one that still
    // misses it.
    let mut room: Vec<usize> = texts.iter().map(|t| squash(t).len()).collect();
    let mut found = vec![None; lines.len()];
    // Searching is lines x text. A page of a book takes 0.5 MB; a file made to take
    // hours goes without positions.
    if lines.len().saturating_mul(all.len()) > 200_000_000 {
        return found;
    }

    let mut boxes: Vec<Option<Rect>> = vec![None; texts.len()];
    let mut unclear = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let key = squash(&line.text);
        if key.is_empty() {
            continue;
        }
        let mut hits = containing(&all, &ends, &key);
        if hits.is_empty() && key.contains(is_rtl) {
            hits = containing(&all, &ends, &key.chars().rev().collect::<String>());
        }
        if hits.is_empty() {
            hits.extend(most_words(&all, &ends, &line.text));
        }
        match hits[..] {
            [] => {}
            [only] if key.len() > 3 => {
                found[i] = Some(only);
                room[only] = room[only].saturating_sub(key.len());
                boxes[only] = around(boxes[only].into_iter().chain([line.rect]));
            }
            _ => unclear.push((i, key.len(), hits)),
        }
    }
    // What fits several texts goes to the nearest with room, nearest pairs first.
    let distance = |boxes: &[Option<Rect>], text: usize, line: usize| {
        boxes[text].map_or(f32::MAX, |b| b.distance(&lines[line].rect))
    };
    let mut unclear: Vec<_> = unclear
        .into_iter()
        .map(|(i, len, hits)| {
            let nearest = hits.iter().map(|t| distance(&boxes, *t, i));
            (nearest.fold(f32::MAX, f32::min), i, len, hits)
        })
        .collect();
    unclear.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, i, len, hits) in unclear {
        let best = hits
            .into_iter()
            .filter(|t| room[*t] >= len)
            .min_by(|a, b| distance(&boxes, *a, i).total_cmp(&distance(&boxes, *b, i)));
        if let Some(t) = best {
            found[i] = Some(t);
            room[t] -= len;
            boxes[t] = around(boxes[t].into_iter().chain([lines[i].rect]));
        }
    }
    found
}

/// The texts that contain `key`. `ends` are the ends of the texts in `all`.
fn containing(all: &str, ends: &[usize], key: &str) -> Vec<usize> {
    let mut hits: Vec<usize> = all
        .match_indices(key)
        .take(64)
        .map(|(at, _)| ends.partition_point(|end| *end <= at))
        .collect();
    hits.dedup();
    hits
}

/// The text that contains most of the words of `line`, if it has at least half: the
/// parser ordered or spelled some of them differently.
fn most_words(all: &str, ends: &[usize], line: &str) -> Option<usize> {
    let words: Vec<&str> = line.split(' ').filter(|w| w.chars().count() > 2).collect();
    let mut votes: Vec<usize> = words
        .iter()
        .take(32)
        .flat_map(|w| containing(all, ends, w))
        .collect();
    votes.sort_unstable();
    votes
        .chunk_by(|a, b| a == b)
        .max_by_key(|same| same.len())
        .filter(|same| 2 * same.len() >= words.len().min(32))
        .map(|same| same[0])
}

/// The lines of a listing as printed: indented, and with its blank lines. `None` when
/// they are not all monospaced.
pub(crate) fn code(lines: &[&Line]) -> Option<String> {
    let spans: Vec<(&Line, &Vec<Span>)> = lines
        .iter()
        .map(|l| Some((*l, l.mono.as_ref()?)))
        .collect::<Option<_>>()?;
    let left = around(lines.iter().map(|l| l.rect))?.x0;
    // Width of one character, from the longest span.
    let pitch = spans
        .iter()
        .flat_map(|(_, spans)| spans.iter())
        .map(|s| (s.text.trim_end().chars().count(), s.rect.width()))
        .max_by_key(|(chars, _)| *chars)
        .map(|(chars, width)| width / chars.max(1) as f32)
        .filter(|w| *w > 0.1)?;
    let mut rows: Vec<(f32, String)> = Vec::new();
    for same in spans.chunk_by(|a, b| a.0.row == b.0.row) {
        let mut text = String::new();
        let mut end = left;
        for s in same.iter().flat_map(|(_, spans)| spans.iter()) {
            let gap = ((s.rect.x0 - end) / pitch).round().clamp(0.0, 400.0) as usize;
            text.extend(std::iter::repeat_n(' ', gap));
            // The box ends with the last visible character.
            text += s.text.trim_end();
            end = s.rect.x1;
        }
        rows.push((same[0].0.rect.y0, text.trim_end().to_owned()));
    }
    let step = rows
        .windows(2)
        .map(|w| w[0].0 - w[1].0)
        .filter(|d| *d > 0.0)
        .fold(f32::INFINITY, f32::min);
    let mut out = String::new();
    let mut above = None;
    for (y, text) in rows {
        if let Some(above) = above {
            out += if above - y > 1.7 * step { "\n\n" } else { "\n" };
        }
        out += &text;
        above = Some(y);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str, x: f32, y: f32) -> Span {
        Span {
            text: text.into(),
            rect: Rect::new(x, y, 5.0 * text.chars().count() as f32, 10.0),
            size: 10.0,
            mono: true,
        }
    }

    fn texts(lines: &[Line]) -> Vec<&str> {
        lines.iter().map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn spans_become_lines_split_at_columns() {
        let lines = lines(vec![
            span("right", 300.0, 700.0),
            span("left", 10.0, 700.0),
            span("side", 35.0, 700.0),
            span("below", 10.0, 688.0),
        ]);
        assert_eq!(texts(&lines), ["left side", "right", "below"]);
        assert_eq!(lines[0].row, lines[1].row);
    }

    #[test]
    fn right_to_left_lines_keep_numbers_readable() {
        let lines = lines(vec![
            span("םולש", 100.0, 0.0),
            span("12", 85.0, 0.0),
            span("34", 72.0, 0.0),
        ]);
        assert_eq!(texts(&lines), ["םולש 34 12"]);
    }

    #[test]
    fn lines_find_their_text() {
        let page = lines(vec![
            span("The first line of", 10.0, 700.0),
            span("a paragraph", 10.0, 688.0),
            span("Yes", 10.0, 600.0),
            span("Yes", 10.0, 500.0),
            span("another paragraph", 10.0, 512.0),
            span("page 7", 10.0, 20.0),
        ]);
        let made = [
            "The first line of a paragraph".to_owned(),
            "Yes".to_owned(),
            "another paragraph Yes".to_owned(),
        ];
        assert_eq!(
            assign(&page, &made),
            [Some(0), Some(0), Some(1), Some(2), Some(2), None]
        );
    }

    #[test]
    fn code_keeps_indentation_and_blank_lines() {
        let page = lines(vec![
            span("if x {", 10.0, 700.0),
            span("y();", 30.0, 688.0),
            span("}", 10.0, 676.0),
            span("z();", 10.0, 652.0),
        ]);
        let page: Vec<&Line> = page.iter().collect();
        assert_eq!(code(&page).as_deref(), Some("if x {\n    y();\n}\n\nz();"));
    }
}
