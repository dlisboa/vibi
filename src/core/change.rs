//! A change as the positions outside the edit see it.
//!
//! A `ChangeSet` can move any position, but it does not know the text
//! that it changes. Two rules need more than the ops:
//!
//! - **A line added above.** `O` and `P` insert at the start of a line, at
//!   the exact place of a mark in column 0. The mark must go down with
//!   its line. The same insert in the middle of a line must not move it.
//! - **Lines that move.** `:m` deletes lines and inserts them again. The
//!   ops alone put a mark on these lines at the gap.
//!
//! `Change` keeps the changeset with these two facts. It does not keep the
//! old text: one event can make many changes (`:g`), and each rope that
//! stays alive costs memory.
//!
//! `map_mark` is the one rule for each position that stays on its line and
//! at its text: the marks, the tracked lines of `:g`, the entries of the
//! jump list and the cursors of the other windows. See `docs/rope.md` §6.

use std::ops::{Range, RangeInclusive};

use ropey::Rope;

use super::changeset::{Assoc, ChangeSet, Edit, Op};
use super::position::next_line_start;

/// A changeset and what the ops do not tell. See the module doc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    set: ChangeSet,
    /// The starts of the lines of the old text that go down, because text
    /// with a line break is inserted there.
    lines_down: Vec<usize>,
    moved: Option<Moved>,
}

/// The chars `from` of the old text are at `to` in the new text.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Moved {
    from: Range<usize>,
    to: usize,
}

impl Change {
    /// The change that `set` makes to `old`.
    pub fn new(set: ChangeSet, old: &Rope) -> Self {
        Self {
            lines_down: lines_down(&set, old),
            set,
            moved: None,
        }
    }

    /// Move `lines` of `text` above line `before`, which is not one of them.
    /// `before` is the number of lines to move them to the end. A text that
    /// ends without a line break still ends without one.
    pub fn move_lines(text: &Rope, lines: RangeInclusive<usize>, before: usize) -> Self {
        let from = text.line_to_char(*lines.start())..next_line_start(text, *lines.end());
        let at = text.line_to_char(before.min(text.len_lines()));
        let moved = text.slice(from.clone()).to_string();
        let ends_line = |end: usize| end == 0 || text.char(end - 1) == '\n';
        let (edits, to) = if at >= from.end {
            // The line break of a last line without one goes in front.
            let (break_before, body) = if ends_line(at) {
                ("", moved.as_str())
            } else {
                ("\n", moved.strip_suffix('\n').unwrap_or(&moved))
            };
            let insert = Edit::insert(at, format!("{break_before}{body}"));
            let to = at - from.len() + break_before.len();
            ([Edit::delete(from.clone()), insert], to)
        } else if ends_line(from.end) {
            ([Edit::insert(at, moved), Edit::delete(from.clone())], at)
        } else {
            let insert = Edit::insert(at, format!("{moved}\n"));
            ([insert, Edit::delete(from.start - 1..from.end)], at)
        };
        let set = ChangeSet::from_edits(text.len_chars(), edits);
        Self {
            moved: Some(Moved { from, to }),
            ..Self::new(set, text)
        }
    }

    /// The changeset.
    pub fn set(&self) -> &ChangeSet {
        &self.set
    }

    /// The changeset, without the rest.
    pub fn into_set(self) -> ChangeSet {
        self.set
    }

    /// Where a position that stays on its line and at its text is in the
    /// new text.
    pub fn map_mark(&self, pos: usize) -> usize {
        if self.lines_down.binary_search(&pos).is_ok() {
            self.map_line_start(pos)
        } else {
            self.map(pos, Assoc::InLine)
        }
    }

    /// Where the start of a line is in the new text.
    pub fn map_line_start(&self, pos: usize) -> usize {
        self.map(pos, Assoc::LineStart)
    }

    fn map(&self, pos: usize, assoc: Assoc) -> usize {
        match &self.moved {
            Some(moved) if moved.from.contains(&pos) => moved.to + (pos - moved.from.start),
            _ => self.set.map_pos(pos, assoc),
        }
    }
}

/// The line starts of `old` at which `set` inserts text with a line break,
/// in order. At the end of the text there is no line that can go down.
fn lines_down(set: &ChangeSet, old: &Rope) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut pos = 0;
    for op in set.ops() {
        match op {
            Op::Retain(n) | Op::Delete(n) => pos += n,
            Op::Insert(text) => {
                let line_start = pos == 0 || old.char(pos - 1) == '\n';
                if pos < old.len_chars() && line_start && text.contains('\n') {
                    starts.push(pos);
                }
            }
        }
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` after the change, and the mark at each char of it.
    fn moved(text: &str, lines: RangeInclusive<usize>, before: usize) -> (String, Vec<usize>) {
        let old = Rope::from_str(text);
        let change = Change::move_lines(&old, lines, before);
        let mut new = old.clone();
        change.set().apply(&mut new);
        let marks = (0..old.len_chars()).map(|p| change.map_mark(p)).collect();
        (new.to_string(), marks)
    }

    #[test]
    fn moved_lines_take_their_marks_with_them() {
        let down = ("b\nc\na\n".to_string(), vec![4, 5, 0, 1, 2, 3]);
        assert_eq!(moved("a\nb\nc\n", 0..=0, 3), down);
        let up = ("c\na\nb\n".to_string(), vec![2, 3, 4, 5, 0, 1]);
        assert_eq!(moved("a\nb\nc\n", 2..=2, 0), up);
        let two = ("a\nd\nb\nc\n".to_string(), vec![0, 1, 4, 5, 6, 7, 2, 3]);
        assert_eq!(moved("a\nb\nc\nd\n", 1..=2, 4), two);
    }

    #[test]
    fn moved_lines_keep_a_text_without_a_last_line_break() {
        let (text, marks) = moved("a\nb\nc", 0..=0, 3);
        assert_eq!(text, "b\nc\na");
        assert_eq!((marks[0], marks[2], marks[4]), (4, 0, 2));
        let (text, marks) = moved("a\nb\nc", 2..=2, 0);
        assert_eq!(text, "c\na\nb");
        assert_eq!((marks[0], marks[2], marks[4]), (2, 4, 0));
    }

    #[test]
    fn only_a_line_start_goes_down_with_a_line_break() {
        let old = Rope::from_str("ab\ncd\n");
        let at = |pos| Change::new(ChangeSet::insert(6, pos, "x\n"), &old).map_mark(pos);
        assert_eq!(at(0), 2);
        assert_eq!(at(1), 1, "the middle of a line");
        assert_eq!(at(3), 5);
        assert_eq!(at(6), 6, "no line starts at the end of the text");
        let typed = Change::new(ChangeSet::insert(6, 3, "x"), &old);
        assert_eq!(typed.map_mark(3), 3, "no line break");
    }
}
