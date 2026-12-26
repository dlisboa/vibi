//! Conversions between char indices and (line, col) positions.
//!
//! A position is a char index into the rope (see `docs/rope.md`). Some
//! code needs a line and a column instead, for example the renderer and
//! the `j` and `k` motions. This module converts between the two forms.
//!
//! `col` counts chars, not bytes and not screen cells. For screen cells,
//! see `core::width`.
//!
//! In the rope, a file that ends with `\n` has one more, empty line after
//! that `\n`. Vi does not show that line, and the cursor cannot go there.
//! `last_line` gives the last line that vi shows.
//!
//! The module also gives the parts of a line, so that no other code must
//! compute them. All results are char indices:
//!
//! ```text
//!       ····fn main() {␊
//!       │   │          ││
//!       │   indent_end │next_line_start
//!       │              line_end_char
//!       Rope::line_to_char
//! ```

use std::ops::Range;

use ropey::Rope;

use super::chars::is_blank;

/// A line and a column, both counted from 0. `col` counts chars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Pos {
    /// The line, counted from 0.
    pub line: usize,
    /// The column in chars, counted from 0.
    pub col: usize,
}

/// Convert a char index to a line and a column.
///
/// An index past the end of the text is clamped to the end.
pub fn char_to_pos(text: &Rope, idx: usize) -> Pos {
    let idx = idx.min(text.len_chars());
    let line = text.char_to_line(idx);
    Pos {
        line,
        col: idx - text.line_to_char(line),
    }
}

/// Convert a line and a column to a char index.
///
/// The line is clamped to `last_line`. The column is clamped to the length
/// of the line without its line ending, so the result can be the position
/// of the `\n`. Normal mode moves the cursor back by one from there.
pub fn pos_to_char(text: &Rope, pos: Pos) -> usize {
    let line = pos.line.min(last_line(text));
    text.line_to_char(line) + pos.col.min(line_len_no_eol(text, line))
}

/// The line that holds the char index `pos`, but never past `last_line`.
///
/// The end of a text that ends with `\n` is on a line that vi does not
/// show. There, the result is the line before it.
pub fn visible_line(text: &Rope, pos: usize) -> usize {
    text.char_to_line(pos.min(text.len_chars()))
        .min(last_line(text))
}

/// The last line that vi shows, counted from 0.
///
/// A trailing `\n` does not start a new visible line. An empty text has
/// one line, line 0.
pub fn last_line(text: &Rope) -> usize {
    let lines = text.len_lines();
    let last_is_empty = text.line(lines - 1).len_chars() == 0;
    if lines > 1 && last_is_empty {
        lines - 2
    } else {
        lines - 1
    }
}

/// The number of chars in `line`, without the `\n` at its end.
pub fn line_len_no_eol(text: &Rope, line: usize) -> usize {
    let slice = text.line(line);
    let len = slice.len_chars();
    if len > 0 && slice.char(len - 1) == '\n' {
        len - 1
    } else {
        len
    }
}

/// The char index of the `\n` at the end of `line`. If the line has no
/// `\n`, this is the end of the text.
pub fn line_end_char(text: &Rope, line: usize) -> usize {
    text.line_to_char(line) + line_len_no_eol(text, line)
}

/// The char index after the `\n` of `line`: the start of the next line. If
/// the line has no `\n`, this is the end of the text.
pub fn next_line_start(text: &Rope, line: usize) -> usize {
    text.line_to_char((line + 1).min(text.len_lines()))
}

/// The chars of `line`, without the `\n` at its end.
pub fn line_bounds(text: &Rope, line: usize) -> Range<usize> {
    text.line_to_char(line)..line_end_char(text, line)
}

/// The text of `line`, without the `\n` at its end.
pub fn line_text(text: &Rope, line: usize) -> String {
    text.slice(line_bounds(text, line)).to_string()
}

/// The char index after the indent of `line`: the first char that is not a
/// space or a tab. On a line with only blanks, this is `line_end_char`.
pub fn indent_end(text: &Rope, line: usize) -> usize {
    let blanks = text.line(line).chars().take_while(|&c| is_blank(c));
    text.line_to_char(line) + blanks.count()
}

/// The indent of `line`: its leading spaces and tabs.
pub fn indent_text(text: &Rope, line: usize) -> String {
    text.slice(text.line_to_char(line)..indent_end(text, line))
        .to_string()
}

/// Split a line into its indent (leading spaces and tabs) and the rest.
pub fn split_indent(line: &str) -> (&str, &str) {
    line.split_at(line.len() - line.trim_start_matches(is_blank).len())
}

/// The first non-blank char of `line`. On a line with only blanks, the last
/// char.
pub fn first_non_blank(text: &Rope, line: usize) -> usize {
    clamp_normal(text, indent_end(text, line))
}

/// Clamp `pos` for normal mode: the cursor is on a char, never on a line
/// ending. On an empty line, the cursor is at the start of the line.
///
/// Motions can return the position of a line ending (see `core::motion`).
/// Normal-mode commands call this function on the result.
pub fn clamp_normal(text: &Rope, pos: usize) -> usize {
    let end = line_end_char(text, visible_line(text, pos));
    if pos < end {
        super::grapheme::grapheme_start(text, pos)
    } else {
        super::grapheme::prev_grapheme(text, end)
    }
}

/// Clamp `pos` for a visual mode: the cursor is on a char or on the line
/// ending, so that a selection can take the line ending.
pub fn clamp_visual(text: &Rope, pos: usize) -> usize {
    let end = line_end_char(text, visible_line(text, pos));
    if pos < end {
        super::grapheme::grapheme_start(text, pos)
    } else {
        end
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ropey::Rope;

    #[test]
    fn pos_roundtrip_ascii() {
        let text = Rope::from_str("ab\ncd\nef");
        for idx in 0..text.len_chars() {
            assert_eq!(pos_to_char(&text, char_to_pos(&text, idx)), idx);
        }
        assert_eq!(char_to_pos(&text, 4), Pos { line: 1, col: 1 });
    }

    #[test]
    fn pos_to_char_clamps_past_eol() {
        let text = Rope::from_str("ab\ncd");
        assert_eq!(pos_to_char(&text, Pos { line: 0, col: 9 }), 2);
        assert_eq!(pos_to_char(&text, Pos { line: 9, col: 0 }), 3);
    }

    #[test]
    fn last_line_ignores_trailing_newline() {
        assert_eq!(last_line(&Rope::from_str("a\nb\n")), 1);
        assert_eq!(last_line(&Rope::from_str("a\nb")), 1);
        assert_eq!(last_line(&Rope::from_str("")), 0);
        assert_eq!(last_line(&Rope::from_str("\n")), 0);
        assert_eq!(last_line(&Rope::from_str("\n\n")), 1);
    }

    #[test]
    fn only_lf_is_a_line_break() {
        assert_eq!(Rope::from_str("a\rb").len_lines(), 1);
        assert_eq!(Rope::from_str("a\u{2028}b\u{85}c").len_lines(), 1);
        assert_eq!(line_len_no_eol(&Rope::from_str("a\rb\n"), 0), 3);
    }

    #[test]
    fn clamp_normal_keeps_cursor_on_a_char() {
        let text = Rope::from_str("abc\n\nx\n");
        assert_eq!(clamp_normal(&text, 1), 1);
        assert_eq!(
            clamp_normal(&text, 3),
            2,
            "the newline of line 0 goes to its last char"
        );
        assert_eq!(
            clamp_normal(&text, 4),
            4,
            "an empty line stays at its start"
        );
        assert_eq!(
            clamp_normal(&text, 7),
            5,
            "the end of the text goes to the last char"
        );
        assert_eq!(clamp_normal(&Rope::from_str(""), 5), 0);
    }

    #[test]
    fn clamp_visual_keeps_the_line_ending() {
        let text = Rope::from_str("ab\n\nae\u{301}\n");
        assert_eq!([0, 1, 2, 3].map(|p| clamp_visual(&text, p)), [0, 1, 2, 3]);
        assert_eq!(clamp_visual(&text, 6), 5, "the start of the grapheme");
        assert_eq!(clamp_visual(&text, 7), 7);
        assert_eq!(clamp_visual(&text, 8), 7, "the last line");
    }

    #[test]
    fn visible_line_stops_at_the_last_line() {
        let text = Rope::from_str("a\nb\n");
        assert_eq!(visible_line(&text, 0), 0);
        assert_eq!(visible_line(&text, 4), 1, "the end of the text");
        assert_eq!(visible_line(&text, 9), 1);
        assert_eq!(visible_line(&Rope::new(), 0), 0);
    }

    #[test]
    fn next_line_start_ends_at_the_end_of_the_text() {
        let text = Rope::from_str("ab\ncd");
        assert_eq!(next_line_start(&text, 0), 3);
        assert_eq!(next_line_start(&text, 1), 5, "no line break after cd");
        assert_eq!(next_line_start(&text, 9), 5);
        let text = Rope::from_str("ab\n");
        assert_eq!(next_line_start(&text, 0), 3);
        assert_eq!(next_line_start(&text, 1), 3);
        assert_eq!(next_line_start(&Rope::new(), 0), 0);
    }

    #[test]
    fn line_text_has_no_line_break() {
        let text = Rope::from_str("ab\n\ncd");
        assert_eq!(line_text(&text, 0), "ab");
        assert_eq!(line_text(&text, 1), "");
        assert_eq!(line_text(&text, 2), "cd");
        assert_eq!(line_bounds(&text, 2), 4..6);
        assert_eq!(line_text(&Rope::from_str("a\r\n"), 0), "a\r");
    }

    #[test]
    fn the_indent_is_spaces_and_tabs_only() {
        let text = Rope::from_str("\t  ab\n  \n\u{a0}x");
        assert_eq!(indent_end(&text, 0), 3);
        assert_eq!(indent_text(&text, 0), "\t  ");
        assert_eq!(indent_end(&text, 1), 8, "a blank line is all indent");
        assert_eq!(indent_end(&text, 2), 9, "a no-break space is a char");
        assert_eq!(first_non_blank(&text, 0), 3);
        assert_eq!(first_non_blank(&text, 1), 7);
        assert_eq!(split_indent("\t  ab "), ("\t  ", "ab "));
        assert_eq!(split_indent("  "), ("  ", ""));
        assert_eq!(split_indent(""), ("", ""));
    }

    #[test]
    fn line_len_and_end_exclude_line_ending() {
        let text = Rope::from_str("abc\nd");
        assert_eq!(line_len_no_eol(&text, 0), 3);
        assert_eq!(line_len_no_eol(&text, 1), 1);
        assert_eq!(line_end_char(&text, 0), 3);
        assert_eq!(line_end_char(&text, 1), 5);
    }
}
