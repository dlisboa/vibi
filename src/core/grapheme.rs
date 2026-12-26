//! Extended grapheme cluster boundaries and widths (`unicode-segmentation`,
//! ADR 0010).
//!
//! `core` stores positions as char indices. These helpers map between char
//! indices and grapheme cluster boundaries on a line so `h`, `l`, `x` and
//! rendering treat a family emoji, flag emoji or combining accent as one unit.

use std::ops::Range;

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::position::line_bounds;
use super::width::char_width;

/// Char index of the next grapheme cluster boundary after `pos` on the same
/// line. At the end of the line, `pos`.
pub fn next_grapheme(text: &Rope, pos: usize) -> usize {
    let pos = pos.min(text.len_chars());
    cluster_at(text, pos).map_or(pos, |cluster| cluster.end)
}

/// Char index of the previous grapheme cluster start before `pos` on the same
/// line. At the start of the line, `pos`.
pub fn prev_grapheme(text: &Rope, pos: usize) -> usize {
    let pos = pos.min(text.len_chars());
    let before = pos.checked_sub(1).and_then(|p| cluster_at(text, p));
    before.map_or(pos, |cluster| cluster.start)
}

/// Char index of the start of the grapheme cluster containing `pos` on its line.
pub fn grapheme_start(text: &Rope, pos: usize) -> usize {
    let pos = pos.min(text.len_chars());
    if pos == text.line_to_char(text.char_to_line(pos)) {
        // The start of a line starts a cluster. Do not read the line.
        return pos;
    }
    cluster_at(text, pos).map_or(pos, |cluster| cluster.start)
}

/// The grapheme cluster that holds the char at `pos`. `None` if `pos` is on
/// a line break or at the end of the text.
fn cluster_at(text: &Rope, pos: usize) -> Option<Range<usize>> {
    let line = line_bounds(text, text.char_to_line(pos));
    if pos >= line.end {
        return None;
    }
    let mut start = line.start;
    for g in text.slice(line).to_string().graphemes(true) {
        let end = start + g.chars().count();
        if pos < end {
            return Some(start..end);
        }
        start = end;
    }
    None
}

/// Display width of a single grapheme cluster `g` starting at `at_col`.
pub fn grapheme_width(g: &str, tab_width: usize, at_col: usize) -> usize {
    let mut chars = g.chars();
    let Some(first) = chars.next() else {
        return 0;
    };
    if chars.next().is_none() {
        return char_width(first, tab_width, at_col);
    }
    // Multi-codepoint cluster: ZWJ sequences and flag regional indicators render
    // as a 2-cell emoji in modern terminals; combining marks keep the base width.
    if g.contains('\u{200d}') || is_regional_indicator(first) {
        return 2;
    }
    g.width().min(2)
}

fn is_regional_indicator(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grapheme_boundaries_stay_on_the_line() {
        let text = Rope::from_str("a\nb");
        assert_eq!(next_grapheme(&text, 1), 1, "on the line break");
        assert_eq!(prev_grapheme(&text, 2), 2, "at the start of the line");
        assert_eq!(next_grapheme(&text, 3), 3, "at the end of the text");
        assert_eq!(prev_grapheme(&text, 0), 0);
        assert_eq!(grapheme_start(&text, 1), 1);
        assert_eq!(grapheme_start(&text, 9), 3);
    }

    #[test]
    fn grapheme_boundaries_ascii_combining_and_emoji() {
        let text = Rope::from_str("e\u{0301}👨‍👩‍👧‍👦🇧🇷a\n");
        assert_eq!(next_grapheme(&text, 0), 2);
        assert_eq!(next_grapheme(&text, 2), 9);
        assert_eq!(next_grapheme(&text, 9), 11);
        assert_eq!(next_grapheme(&text, 11), 12);
        assert_eq!(prev_grapheme(&text, 12), 11);
        assert_eq!(prev_grapheme(&text, 11), 9);
        assert_eq!(prev_grapheme(&text, 9), 2);
        assert_eq!(prev_grapheme(&text, 2), 0);
        assert_eq!(grapheme_width("e\u{0301}", 4, 0), 1);
        assert_eq!(grapheme_width("👨‍👩‍👧‍👦", 4, 0), 2);
        assert_eq!(grapheme_width("🇧🇷", 4, 0), 2);
    }
}
