//! The text that an operator or a text object covers.
//!
//! `motion_range` turns a motion into an `OpRange`, with vi's rules for
//! exclusive, inclusive and linewise motions. `docs/vi-grammar.md` §3 has
//! examples of the special cases:
//!
//! - `cw` acts like `ce` (`change_word_range`).
//! - `dw` at the end of a line does not join lines.
//! - An exclusive motion that ends at the start of a line stops at the end
//!   of the line before it.

use std::ops::RangeInclusive;

use ropey::Rope;

use super::chars::{char_class, is_blank};
use super::cursor::{Cursor, Cursors};
use super::motion::{Motion, MotionCtx, MotionKind, MotionResult, apply_motion};
use super::position::{line_end_char, next_line_start, visible_line};

/// The text that an operator acts on, or that a text object selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpRange {
    /// The first char.
    pub start: usize,
    /// The char after the last char.
    pub end: usize,
    /// True if the range is whole lines.
    pub linewise: bool,
}

impl OpRange {
    /// The chars `start..end`.
    pub fn chars(start: usize, end: usize) -> Self {
        Self {
            start,
            end,
            linewise: false,
        }
    }

    /// Whole lines `first..=last`, including the line ending of `last`.
    pub fn whole_lines(text: &Rope, first: usize, last: usize) -> Self {
        Self {
            start: text.line_to_char(first),
            end: next_line_start(text, last),
            linewise: true,
        }
    }

    /// The lines that the range touches. A range that ends at the start of
    /// a line does not touch that line.
    pub fn lines(&self, text: &Rope) -> RangeInclusive<usize> {
        let last_char = self.end.saturating_sub(1).max(self.start);
        text.char_to_line(self.start)..=visible_line(text, last_char)
    }
}

/// The ranges of an operator, in the order of the cursors. A cursor has one
/// range or none. A cursor with a block selection has one per line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpRanges {
    /// The ranges.
    pub list: Vec<OpRange>,
    /// The index of the range of the primary cursor.
    pub primary: usize,
}

impl OpRanges {
    /// One range.
    pub fn single(range: OpRange) -> Self {
        Self {
            list: vec![range],
            primary: 0,
        }
    }

    /// The ranges that `ranges_of` gives for each cursor: one or none, or
    /// one per line for a block. The first range of the primary cursor is
    /// the primary one. If that cursor has none, it is the first of all.
    pub fn of_cursors<R>(cursors: &Cursors, ranges_of: impl Fn(&Cursor) -> R) -> Self
    where
        R: IntoIterator<Item = OpRange>,
    {
        let mut list = Vec::new();
        let mut primary = 0;
        for (i, cursor) in cursors.iter().enumerate() {
            let first = list.len();
            list.extend(ranges_of(cursor));
            if i == cursors.primary_index() && first < list.len() {
                primary = first;
            }
        }
        Self { list, primary }
    }

    /// The ranges sorted by start, without each range that overlaps the one
    /// before it. The range before a dropped primary range becomes the
    /// primary one.
    #[must_use]
    pub fn without_overlaps(self) -> Self {
        let mut ranges: Vec<(usize, OpRange)> = self.list.into_iter().enumerate().collect();
        ranges.sort_by_key(|(_, range)| range.start);
        let mut list: Vec<OpRange> = Vec::new();
        let mut primary = 0;
        for (i, range) in ranges {
            if list.last().is_none_or(|last| range.start >= last.end) {
                list.push(range);
            }
            if i == self.primary {
                primary = list.len() - 1;
            }
        }
        Self { list, primary }
    }

    /// Linewise ranges as whole lines, sorted. Ranges that share a line
    /// become one range. It is primary if one of them was.
    #[must_use]
    pub fn merged_lines(self, text: &Rope) -> Self {
        let mut ranges: Vec<(usize, (usize, usize))> = self
            .list
            .iter()
            .map(|range| range.lines(text).into_inner())
            .enumerate()
            .collect();
        ranges.sort_by_key(|&(_, lines)| lines);
        let mut merged: Vec<(usize, usize)> = Vec::new();
        let mut primary = 0;
        for (i, (first, last)) in ranges {
            match merged.last_mut() {
                Some(before) if first <= before.1 => before.1 = before.1.max(last),
                _ => merged.push((first, last)),
            }
            if i == self.primary {
                primary = merged.len() - 1;
            }
        }
        let whole = |(first, last)| OpRange::whole_lines(text, first, last);
        Self {
            list: merged.into_iter().map(whole).collect(),
            primary,
        }
    }

    /// The start of each range.
    pub fn starts(&self) -> Vec<usize> {
        self.list.iter().map(|range| range.start).collect()
    }
}

/// The range for a motion result. `None` if the range is empty.
pub fn motion_range(
    text: &Rope,
    from: usize,
    motion: Motion,
    res: &MotionResult,
) -> Option<OpRange> {
    let (start, end) = (from.min(res.pos), from.max(res.pos));
    match res.kind {
        MotionKind::Linewise => Some(OpRange::whole_lines(
            text,
            text.char_to_line(start),
            text.char_to_line(end),
        )),
        MotionKind::Inclusive => Some(OpRange::chars(start, (end + 1).min(text.len_chars()))),
        MotionKind::Exclusive => {
            exclusive_range(text, start, end, matches!(motion, Motion::WordStart { .. }))
        }
    }
}

/// An exclusive range, with vi's rule for an end at the start of a line:
/// the end moves to the end of the line before it. For other motions than
/// `w`, the range also becomes linewise if the start is at or before the
/// first non-blank char of its line (`:h exclusive-linewise`).
///
/// For `w`, "the start of a line" includes the indent: `dw` on the last
/// word of a line never deletes into the next line.
fn exclusive_range(
    text: &Rope,
    start: usize,
    mut end: usize,
    word_motion: bool,
) -> Option<OpRange> {
    let (start_line, end_line) = (text.char_to_line(start), text.char_to_line(end));
    let line_start = text.line_to_char(end_line);
    let at_line_start = if word_motion {
        only_blanks(text, line_start, end)
    } else {
        end == line_start
    };
    if end_line > start_line && at_line_start {
        if !word_motion && only_blanks(text, text.line_to_char(start_line), start) {
            return Some(OpRange::whole_lines(text, start_line, end_line - 1));
        }
        end = line_end_char(text, end_line - 1);
    }
    (end > start).then_some(OpRange::chars(start, end))
}

/// True if all chars in `from..to` are spaces or tabs.
fn only_blanks(text: &Rope, from: usize, to: usize) -> bool {
    text.slice(from..to).chars().all(is_blank)
}

/// The range of `cw` (`cW` if `big`) on a non-blank char: to the end of the
/// word. On the last char of a word, `ce` would go to the next word, so the
/// first step is the char itself.
pub fn change_word_range(
    text: &Rope,
    cursor: &Cursor,
    big: bool,
    count: Option<usize>,
    ctx: &MotionCtx<'_>,
) -> Option<OpRange> {
    let pos = cursor.pos;
    let class = char_class(text.char(pos), big);
    let at_word_end = pos + 1 >= text.len_chars() || char_class(text.char(pos + 1), big) != class;
    let steps = count.unwrap_or(1) - usize::from(at_word_end);
    let last = if steps == 0 {
        pos
    } else {
        apply_motion(text, cursor, Motion::WordEnd { big }, Some(steps), ctx)?.pos
    };
    Some(OpRange::chars(pos, last + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_a_range() {
        let text = Rope::from_str("ab\ncd\nef\n");
        assert_eq!(OpRange::chars(1, 2).lines(&text), 0..=0);
        assert_eq!(OpRange::chars(1, 3).lines(&text), 0..=0, "ends at line 1");
        assert_eq!(OpRange::chars(1, 4).lines(&text), 0..=1);
        assert_eq!(OpRange::chars(4, 4).lines(&text), 1..=1, "an empty range");
        assert_eq!(OpRange::whole_lines(&text, 1, 2).lines(&text), 1..=2);
    }

    #[test]
    fn a_dropped_primary_range_goes_to_the_range_before_it() {
        let ranges = OpRanges {
            list: vec![
                OpRange::chars(0, 4),
                OpRange::chars(4, 9),
                OpRange::chars(6, 8),
            ],
            primary: 2,
        };
        let kept = ranges.without_overlaps();
        assert_eq!(kept.list, vec![OpRange::chars(0, 4), OpRange::chars(4, 9)]);
        assert_eq!(kept.primary, 1);
    }

    #[test]
    fn a_cursor_can_have_several_ranges() {
        let cursors = Cursors::from_positions(&[0, 4, 9], 1);
        let two = |cursor: &Cursor| {
            let at = cursor.pos;
            [OpRange::chars(at, at + 1), OpRange::chars(at + 2, at + 3)]
        };
        let ranges = OpRanges::of_cursors(&cursors, two);
        assert_eq!(ranges.starts(), vec![0, 2, 4, 6, 9, 11]);
        assert_eq!(ranges.primary, 2, "the first range of the primary cursor");
        let first_only = |cursor: &Cursor| (cursor.pos == 0).then_some(OpRange::chars(0, 1));
        assert_eq!(OpRanges::of_cursors(&cursors, first_only).primary, 0);
    }

    #[test]
    fn ranges_without_overlaps_are_sorted() {
        let cursors = Cursors::from_positions(&[3, 5, 8], 1);
        let mirrored = |cursor: &Cursor| {
            let start = 10 - cursor.pos;
            (cursor.pos > 3).then_some(OpRange::chars(start, start + 1))
        };
        let ranges = OpRanges::of_cursors(&cursors, mirrored);
        assert_eq!((ranges.starts(), ranges.primary), (vec![5, 2], 0));
        let ranges = ranges.without_overlaps();
        assert_eq!((ranges.starts(), ranges.primary), (vec![2, 5], 1));
    }

    #[test]
    fn whole_lines_include_the_last_line_ending() {
        let text = Rope::from_str("ab\ncd\nef");
        let range = OpRange::whole_lines(&text, 1, 1);
        assert_eq!((range.start, range.end, range.linewise), (3, 6, true));
        assert_eq!(OpRange::whole_lines(&text, 1, 2).end, 8, "no line ending");
    }
}
