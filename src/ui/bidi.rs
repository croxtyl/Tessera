//! Puts text that runs from right to left into the order it is drawn in.
//!
//! egui shapes a word correctly, but sets words next to each other from left to
//! right, whatever their direction. So the words themselves are put in order here.
use std::{borrow::Cow, ops::Range};
use unicode_bidi::{BidiInfo, Level};

fn turned(c: char) -> bool { matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF) }

/// Whether any of it runs from right to left. Cheap, as most text doesn't.
pub fn needed(text: &str) -> bool { text.chars().any(turned) }

/// Whether the paragraph starts at the right edge.
pub fn from_right(text: &str) -> bool { needed(text) && BidiInfo::new(text, None).paragraphs.first().is_some_and(|p| p.level.is_rtl()) }

/// A part of a line that can be drawn as it is.
#[derive(Debug, PartialEq)]
pub struct Piece { pub range: Range<usize>, /** Read from right to left. */ pub back: bool, pub space: bool }

/// The pieces of one line from left to right, as they appear on screen.
pub fn order(line: &str, from_right: bool) -> Vec<Piece> {
    let base = if from_right { Level::rtl() } else { Level::ltr() };
    let info = BidiInfo::new(line, Some(base));
    let Some(paragraph) = info.paragraphs.first() else { return Vec::new() };
    let (levels, runs) = info.visual_runs(paragraph, paragraph.range.clone());
    let mut out = Vec::new();
    for run in runs {
        let back = levels[run.start].is_rtl();
        // Within words that run back, whatever comes from another font is a piece of its own.
        let class = |c: char| if c.is_whitespace() { 0 } else if back && !turned(c) { 1 } else { 2 };
        let mut pieces: Vec<Piece> = Vec::new();
        for (i, c) in line[run.clone()].char_indices() {
            let (at, end) = (run.start + i, run.start + i + c.len_utf8());
            match pieces.last_mut() {
                Some(last) if class(c) != 1 && line[last.range.clone()].chars().next().is_some_and(|f| class(f) == class(c)) => last.range.end = end,
                _ => pieces.push(Piece { range: at..end, back, space: c.is_whitespace() }),
            }
        }
        if back { pieces.reverse(); }
        out.extend(pieces);
    }
    out
}

/// Brackets open the other way in text that runs back.
pub fn mirrored(text: &str, back: bool) -> Cow<'_, str> {
    if !back || !text.contains(['(', ')', '[', ']', '{', '}', '<', '>', '«', '»']) { return Cow::Borrowed(text); }
    Cow::Owned(text.chars().map(|c| match c { '(' => ')', ')' => '(', '[' => ']', ']' => '[', '{' => '}', '}' => '{', '<' => '>', '>' => '<', '«' => '»', '»' => '«', c => c }).collect())
}

/// One line of text, ready to be given to egui.
pub fn line(text: &str) -> Cow<'_, str> {
    if !needed(text) { return Cow::Borrowed(text); }
    Cow::Owned(order(text, from_right(text)).into_iter().map(|p| mirrored(&text[p.range], p.back).into_owned()).collect())
}

/// Text being edited, with lines already broken: what to draw, and for every
/// character of that which one of the original it shows, and whether it runs back.
/// Both have the same number of characters.
pub fn editable(text: &str, lines: &[Range<usize>]) -> (String, Vec<(usize, bool)>) {
    let (mut out, mut map) = (String::with_capacity(text.len()), Vec::new());
    let mut before = 0;
    let mut right = true;
    for (n, range) in lines.iter().enumerate() {
        let whole = &text[range.clone()];
        // The direction belongs to the paragraph, not to each of its lines.
        if range.start == 0 || text[..range.start].ends_with('\n') { right = from_right(text[range.start..].split('\n').next().unwrap_or_default()); }
        // The space a line is broken at turns into the break.
        let last = whole.chars().next_back().filter(|c| c.is_whitespace() && n + 1 < lines.len());
        let body = &whole[..whole.len() - last.map_or(0, char::len_utf8)];
        for p in order(body, right) {
            let first = before + body[..p.range.start].chars().count();
            let count = body[p.range.clone()].chars().count();
            out.push_str(&mirrored(&body[p.range.clone()], p.back));
            map.extend((0..count).map(|i| (if p.back { first + count - 1 - i } else { first + i }, p.back)));
        }
        before += body.chars().count();
        if last.is_some() { out.push('\n'); map.push((before, right)); before += 1; }
    }
    (out, map)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(line: &str, right: bool) -> Vec<&str> { order(line, right).into_iter().filter(|p| !p.space).map(|p| &line[p.range]).collect() }

    #[test]
    fn mixed_lines_are_ordered() {
        assert!(!needed("plain żółć 日本") && needed("abc שלום"));
        assert!(from_right("שלום abc") && !from_right("abc שלום"));
        assert_eq!(shown("אב abc גד", true), ["גד", "abc", "אב"]);
        assert_eq!(shown("abc אב def", false), ["abc", "אב", "def"]);
    }

    #[test]
    fn words_that_run_back_follow_each_other_to_the_left() {
        assert_eq!(shown("אב גד, הו", true), ["הו", ",", "גד", "אב"]);
        assert_eq!(shown("see אב גד now", false), ["see ", "גד", "אב", "now"].map(str::trim));
        assert_eq!(line("אב (גד) 12 one two"), "one two 12 (גד) אב");
        assert_eq!(line("plain (text)"), "plain (text)");
    }

    #[test]
    fn edited_text_keeps_its_characters() {
        let text = "אב גד הו\nabc אב";
        let (drawn, map) = editable(text, &[0..10, 10..15, 15..23]);
        assert_eq!(drawn, "גד אב\nהו\nabc אב");
        assert_eq!(drawn.chars().count(), text.chars().count());
        let mut all: Vec<_> = map.iter().map(|m| m.0).collect();
        // The first letter is the rightmost of its line.
        assert_eq!(all[4], 0);
        all.sort_unstable();
        assert_eq!(all, (0..text.chars().count()).collect::<Vec<_>>());
    }
}
