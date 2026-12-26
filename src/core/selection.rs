//! Visual selections: which chars a selection covers.
//!
//! A selection is a cursor with an anchor (`Cursor::anchor`) in a visual
//! mode. `selection_spans` turns it into char ranges:
//!
//! ```text
//! Char   one span from the anchor to the head, both included; each end can
//!        be on a line break
//! Line   one span of whole lines, with the last line break
//! Block  one span per line, between two display columns
//! ```
//!
//! `block_rows` gives the lines of a block on which an insert starts. It
//! has a line more than the spans when that line ends at the left edge.
//!
//! A block uses display columns, so tabs and wide chars line up as they
//! do on the screen. The block's right edge is the far edge of the char
//! under the head or the anchor. With `want_col == usize::MAX` (after
//! `$`), the block goes to the end of each line.

use ropey::Rope;

use crate::core::cursor::Cursor;
use crate::core::grapheme::next_grapheme;
use crate::core::position::{char_to_pos, line_len_no_eol, next_line_start};
use crate::core::width::{char_col_at_display, char_width, display_col};

/// The three visual modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualKind {
    /// `v`: chars.
    Char,
    /// `V`: whole lines.
    Line,
    /// `<C-v>`: a rectangle.
    Block,
}

impl VisualKind {
    /// The mode that selects exactly the chars `start..end`: `Char`, or `Line`
    /// for lines up to the end of the text. A charwise selection cannot take
    /// the last line break.
    pub fn of_range(text: &Rope, start: usize, end: usize) -> Self {
        let starts_line = start == 0 || text.char(start - 1) == '\n';
        if starts_line && end > start && is_last_line_break(text, end - 1) {
            Self::Line
        } else {
            Self::Char
        }
    }
}

/// A range of chars, `start..end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// The first char.
    pub start: usize,
    /// The char after the last char.
    pub end: usize,
}

impl Span {
    /// True if the span has no chars.
    pub fn is_empty(self) -> bool {
        self.start == self.end
    }
}

/// The spans that `cursor` selects in mode `kind`. A cursor with no
/// anchor selects the char under it.
pub fn selection_spans(text: &Rope, cursor: &Cursor, kind: VisualKind, tab: usize) -> Vec<Span> {
    let len = text.len_chars();
    let head = cursor.pos.min(len);
    let anchor = cursor.anchor.unwrap_or(head).min(len);
    let (lo, hi) = (anchor.min(head), anchor.max(head));
    match kind {
        VisualKind::Char => vec![Span {
            start: lo,
            end: if is_last_line_break(text, hi) {
                hi
            } else {
                next_grapheme(text, hi).max(hi + 1).min(len)
            },
        }],
        VisualKind::Line => vec![line_span(
            text,
            text.char_to_line(lo),
            text.char_to_line(hi),
        )],
        VisualKind::Block => {
            let mut rows = block_rows(text, cursor, tab);
            rows.retain(|row| !row.is_empty());
            rows
        }
    }
}

/// True if `pos` is the line break at the end of the text and there is text
/// before it on its line. As in vi, a charwise selection cannot take it: the
/// last line does not go away. An empty last line is only its line break.
fn is_last_line_break(text: &Rope, pos: usize) -> bool {
    pos + 1 == text.len_chars()
        && text.char(pos) == '\n'
        && line_len_no_eol(text, text.char_to_line(pos)) > 0
}

/// The display columns `(left, right)` of a block, both included.
pub fn block_columns(
    text: &Rope,
    anchor: usize,
    head: usize,
    to_eol: bool,
    tab: usize,
) -> (usize, usize) {
    let (a_left, a_right) = char_columns(text, anchor, tab);
    let (h_left, h_right) = char_columns(text, head, tab);
    let right = if to_eol {
        usize::MAX
    } else {
        a_right.max(h_right)
    };
    (a_left.min(h_left), right)
}

/// Whole lines `first..=last` with the line break of `last`.
fn line_span(text: &Rope, first: usize, last: usize) -> Span {
    Span {
        start: text.line_to_char(first),
        end: next_line_start(text, last),
    }
}

/// The part of each line that is in the block of `cursor`. It is empty on a
/// line that ends at the left edge of the block: there is no text to change,
/// but `c` and `I` insert there. A line that ends before the left edge has
/// no part.
pub fn block_rows(text: &Rope, cursor: &Cursor, tab: usize) -> Vec<Span> {
    let head = cursor.pos.min(text.len_chars());
    let anchor = cursor.anchor.unwrap_or(head).min(text.len_chars());
    let to_eol = cursor.want_col == Some(usize::MAX);
    let (left, right) = block_columns(text, anchor, head, to_eol, tab);
    let (first, last) = (
        text.char_to_line(anchor.min(head)),
        text.char_to_line(anchor.max(head)),
    );
    (first..=last)
        .filter_map(|line| {
            let len = line_len_no_eol(text, line);
            let start_col = char_col_at_display(text, line, left, tab);
            let line_start = text.line_to_char(line);
            let last_col = char_col_at_display(text, line, right, tab);
            let end_col = if last_col < len {
                next_grapheme(text, line_start + last_col) - line_start
            } else {
                len
            };
            let reaches = start_col < len || display_col(text, line, len, tab) == left;
            reaches.then_some(Span {
                start: line_start + start_col,
                end: line_start + end_col,
            })
        })
        .collect()
}

/// The first and last display column of the char at `pos`.
fn char_columns(text: &Rope, pos: usize, tab: usize) -> (usize, usize) {
    let at = char_to_pos(text, pos);
    let left = display_col(text, at.line, at.col, tab);
    let width = text
        .get_char(pos)
        .filter(|&c| c != '\n')
        .map_or(1, |c| char_width(c, tab, left).max(1));
    (left, left + width - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(text: &str, anchor: usize, pos: usize, kind: VisualKind) -> Vec<(usize, usize)> {
        let cursor = Cursor {
            pos,
            anchor: Some(anchor),
            want_col: None,
        };
        selection_spans(&Rope::from_str(text), &cursor, kind, 4)
            .into_iter()
            .map(|s| (s.start, s.end))
            .collect()
    }

    #[test]
    fn char_and_line_spans() {
        assert_eq!(spans("abcdef", 4, 1, VisualKind::Char), vec![(1, 5)]);
        assert_eq!(spans("ab\ncd\nef", 1, 4, VisualKind::Line), vec![(0, 6)]);
        assert_eq!(spans("ab\ncd", 4, 4, VisualKind::Line), vec![(3, 5)]);
    }

    #[test]
    fn a_char_span_leaves_the_last_line_break() {
        let last = |anchor, pos| spans("ab\ncd\n", anchor, pos, VisualKind::Char);
        assert_eq!(last(0, 2), vec![(0, 3)]);
        assert_eq!(last(3, 5), vec![(3, 5)]);
        assert_eq!(last(5, 5), vec![(5, 5)]);
        assert_eq!(spans("ab\n\n", 3, 3, VisualKind::Char), vec![(3, 4)]);
        let kind = |start, end| VisualKind::of_range(&Rope::from_str("ab\ncd\n"), start, end);
        assert_eq!([kind(0, 3), kind(3, 5)], [VisualKind::Char; 2]);
        assert_eq!([kind(0, 6), kind(3, 6)], [VisualKind::Line; 2]);
    }

    #[test]
    fn block_spans_skip_short_lines() {
        assert_eq!(
            spans("abcd\nx\nijkl", 1, 10, VisualKind::Block),
            vec![(1, 4), (8, 11)]
        );
    }

    #[test]
    fn block_rows_have_the_lines_that_end_at_the_left_edge() {
        let cursor = Cursor {
            pos: 8,
            anchor: Some(1),
            want_col: None,
        };
        let rows = block_rows(&Rope::from_str("ab\nx\n\n\tyz\n"), &cursor, 4);
        let rows: Vec<_> = rows.into_iter().map(|s| (s.start, s.end)).collect();
        assert_eq!(rows, vec![(1, 2), (4, 4), (6, 9)]);
    }

    #[test]
    fn block_with_wide_chars_uses_display_columns() {
        assert_eq!(
            spans("日本x\nabcd", 0, 5, VisualKind::Block),
            vec![(0, 1), (4, 6)]
        );
    }
}
