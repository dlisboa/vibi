//! Cursors: points in the text, with an optional visual-mode anchor.
//!
//! In vibi, as in vi, a cursor is a point, not a selection (ADR 0003). A
//! motion moves the point. A selection exists only in the visual modes:
//! then `anchor` holds the fixed end, and `pos` is the end that moves.
//!
//! A document view always has a `Cursors` list. One cursor is a list of
//! length 1, so the code for multiple cursors is the same as the code for
//! one cursor. The primary cursor controls scrolling.
//!
//! `normalize` keeps the list sorted and without duplicates. Run it after
//! each command that moves or adds cursors. Phase 2C extends it to merge
//! overlapping selections.

use std::ops::RangeInclusive;

use ropey::Rope;

use crate::core::change::Change;
use crate::core::changeset::{Assoc, ChangeSet};
use crate::core::position::clamp_normal;

/// One cursor. All fields are char indices or display columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    /// The char under the cursor. In a selection, the end that moves.
    pub pos: usize,
    /// The fixed end of a visual selection. `None` outside visual modes.
    pub anchor: Option<usize>,
    /// The display column that `j` and `k` try to keep. `None` means
    /// "use the current column".
    pub want_col: Option<usize>,
}

impl Cursor {
    /// A point cursor at `pos`.
    pub fn at(pos: usize) -> Self {
        Self {
            pos,
            anchor: None,
            want_col: None,
        }
    }

    /// A selection of the chars `start..end`, which must not be empty. The
    /// cursor is on the last char.
    pub fn selecting(start: usize, end: usize) -> Self {
        Self {
            pos: end - 1,
            anchor: Some(start),
            want_col: None,
        }
    }

    /// The chars that the cursor covers, as `(start, end)` with `end`
    /// exclusive. A point cursor covers the one char under it.
    pub fn range(&self) -> (usize, usize) {
        let anchor = self.anchor.unwrap_or(self.pos);
        (anchor.min(self.pos), anchor.max(self.pos) + 1)
    }

    /// The cursor after the change `cs`.
    ///
    /// The cursor uses `Assoc::After`: at an insert point it follows its
    /// char to the right. This is also correct for the cursor that typed
    /// the text. `want_col` is cleared, because the line can change.
    #[must_use]
    pub fn map(&self, cs: &ChangeSet) -> Cursor {
        Cursor {
            pos: cs.map_pos(self.pos, Assoc::After),
            anchor: self.anchor.map(|a| cs.map_pos(a, Assoc::After)),
            want_col: None,
        }
    }

    /// The cursor after a change that another view made. It stays on its
    /// line and at its text, as a mark does.
    #[must_use]
    pub fn map_mark(&self, change: &Change) -> Cursor {
        Cursor {
            pos: change.map_mark(self.pos),
            anchor: self.anchor.map(|a| change.map_mark(a)),
            want_col: None,
        }
    }
}

/// The cursors of one view: never empty, sorted after `normalize`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursors {
    list: Vec<Cursor>,
    primary: usize,
}

impl Default for Cursors {
    fn default() -> Self {
        Self::single(0)
    }
}

impl Cursors {
    /// One point cursor at `pos`.
    pub fn single(pos: usize) -> Self {
        Self {
            list: vec![Cursor::at(pos)],
            primary: 0,
        }
    }

    /// One point cursor at each of `positions`, of which there must be one
    /// or more. The cursor of `positions[primary]` is the primary cursor.
    pub fn from_positions(positions: &[usize], primary: usize) -> Self {
        let mut cursors = Self::single(positions[0]);
        let rest = positions[1..].iter().map(|&pos| Cursor::at(pos));
        cursors.list.extend(rest);
        cursors.primary = primary;
        cursors.normalize();
        cursors
    }

    /// The primary cursor.
    pub fn primary(&self) -> &Cursor {
        &self.list[self.primary]
    }

    /// The primary cursor, mutable.
    pub fn primary_mut(&mut self) -> &mut Cursor {
        &mut self.list[self.primary]
    }

    /// All cursors.
    pub fn iter(&self) -> impl Iterator<Item = &Cursor> {
        self.list.iter()
    }

    /// All cursors, mutable. Run `normalize` after changes.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Cursor> {
        self.list.iter_mut()
    }

    /// The number of cursors. Always 1 or more.
    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// Always false: a `Cursors` list is never empty.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// The lines that `lines_of` gives for each cursor, in order and without
    /// duplicates.
    pub fn lines(&self, lines_of: impl Fn(&Cursor) -> RangeInclusive<usize>) -> Vec<usize> {
        let mut lines: Vec<usize> = self.iter().flat_map(lines_of).collect();
        lines.sort_unstable();
        lines.dedup();
        lines
    }

    /// Add a cursor. The primary cursor does not change.
    pub fn push(&mut self, cursor: Cursor) {
        self.list.push(cursor);
    }

    /// Add a cursor and make it the primary cursor.
    pub fn push_primary(&mut self, cursor: Cursor) {
        self.list.push(cursor);
        self.primary = self.list.len() - 1;
    }

    /// Remove the primary cursor. The cursor before it (in position order)
    /// becomes primary. With one cursor, do nothing.
    pub fn remove_primary(&mut self) {
        if self.list.len() > 1 {
            self.list.remove(self.primary);
            self.primary = self.primary.saturating_sub(1).min(self.list.len() - 1);
        }
    }

    /// The index of the primary cursor in position order.
    pub fn primary_index(&self) -> usize {
        self.primary
    }

    /// Map each cursor through `cs`, then normalize.
    pub fn map(&mut self, cs: &ChangeSet) {
        for cursor in &mut self.list {
            *cursor = cursor.map(cs);
        }
        self.normalize();
    }

    /// Map each cursor through a change that another view made
    /// (`Cursor::map_mark`), then normalize.
    pub fn map_marks(&mut self, change: &Change) {
        for cursor in &mut self.list {
            *cursor = cursor.map_mark(change);
        }
        self.normalize();
    }

    /// Move each cursor to a position that is valid in normal mode
    /// (`position::clamp_normal`).
    pub fn clamp_normal(&mut self, text: &Rope) {
        for cursor in &mut self.list {
            cursor.pos = clamp_normal(text, cursor.pos);
        }
    }

    /// Remove all cursors except the primary cursor.
    pub fn collapse_to_primary(&mut self) {
        let primary = *self.primary();
        self.list = vec![primary];
        self.primary = 0;
    }

    /// Sort the cursors by position, remove duplicates, and merge
    /// selections that overlap. If the primary cursor merges, the cursor
    /// that stays becomes primary.
    pub fn normalize(&mut self) {
        let mut tagged: Vec<(Cursor, bool)> = self
            .list
            .iter()
            .enumerate()
            .map(|(i, c)| (*c, i == self.primary))
            .collect();
        tagged.sort_by_key(|(c, _)| (c.range().0, c.pos));
        tagged.dedup_by(|later, kept| {
            let same = later.0.pos == kept.0.pos && later.0.anchor == kept.0.anchor;
            let overlap = later.0.anchor.is_some()
                && kept.0.anchor.is_some()
                && later.0.range().0 < kept.0.range().1;
            if overlap && !same {
                let start = kept.0.range().0.min(later.0.range().0);
                let end = kept.0.range().1.max(later.0.range().1);
                kept.0 = Cursor::selecting(start, end);
            }
            if same || overlap {
                kept.1 |= later.1;
            }
            same || overlap
        });
        self.primary = tagged.iter().position(|(_, p)| *p).unwrap_or(0);
        self.list = tagged.into_iter().map(|(c, _)| c).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::changeset::ChangeSet;

    fn positions(cursors: &Cursors) -> Vec<usize> {
        cursors.iter().map(|c| c.pos).collect()
    }

    #[test]
    fn range_of_point_and_selection() {
        assert_eq!(Cursor::at(3).range(), (3, 4));
        let sel = Cursor {
            pos: 2,
            anchor: Some(5),
            want_col: None,
        };
        assert_eq!(sel.range(), (2, 6));
        assert_eq!(Cursor::selecting(2, 6).range(), (2, 6));
    }

    #[test]
    fn cursor_map_through_insert() {
        let cs = ChangeSet::insert(10, 2, "abc");
        assert_eq!(Cursor::at(5).map(&cs).pos, 8);
        assert_eq!(Cursor::at(1).map(&cs).pos, 1);
        assert_eq!(
            Cursor::at(2).map(&cs).pos,
            5,
            "a cursor at the insert point follows its char"
        );
    }

    #[test]
    fn map_clears_want_col_and_maps_anchor() {
        let c = Cursor {
            pos: 4,
            anchor: Some(6),
            want_col: Some(9),
        };
        let mapped = c.map(&ChangeSet::delete(10, 0..2));
        assert_eq!(
            mapped,
            Cursor {
                pos: 2,
                anchor: Some(4),
                want_col: None
            }
        );
    }

    #[test]
    fn normalize_sorts_merges_duplicates_and_keeps_primary() {
        let mut cursors = Cursors::single(7);
        cursors.push(Cursor::at(2));
        cursors.push(Cursor::at(7));
        cursors.push(Cursor::at(4));
        cursors.normalize();
        assert_eq!(positions(&cursors), vec![2, 4, 7]);
        assert_eq!(cursors.primary().pos, 7);
    }

    #[test]
    fn overlapping_selections_merge() {
        let mut cursors = Cursors::single(1);
        cursors.primary_mut().anchor = Some(0);
        cursors.push(Cursor {
            pos: 3,
            anchor: Some(1),
            want_col: None,
        });
        cursors.normalize();
        assert_eq!(cursors.len(), 1);
        assert_eq!(cursors.primary().range(), (0, 4));
    }

    #[test]
    fn from_positions_merges_and_keeps_primary() {
        let cursors = Cursors::from_positions(&[2, 7, 7], 2);
        assert_eq!(positions(&cursors), vec![2, 7]);
        assert_eq!(cursors.primary().pos, 7);
    }

    #[test]
    fn lines_are_sorted_and_unique() {
        let cursors = Cursors::from_positions(&[4, 5, 1], 0);
        assert_eq!(cursors.lines(|c| c.pos..=c.pos + 1), vec![1, 2, 4, 5, 6]);
    }

    #[test]
    fn push_primary_and_remove_primary() {
        let mut cursors = Cursors::single(1);
        cursors.push_primary(Cursor::at(5));
        assert_eq!(cursors.primary().pos, 5);
        cursors.remove_primary();
        assert_eq!((cursors.len(), cursors.primary().pos), (1, 1));
    }

    #[test]
    fn push_does_not_change_primary() {
        let mut cursors = Cursors::single(1);
        cursors.push(Cursor::at(0));
        assert_eq!(cursors.primary().pos, 1);
        assert_eq!(cursors.len(), 2);
    }

    #[test]
    fn map_all_then_normalize() {
        let mut cursors = Cursors::single(3);
        cursors.push(Cursor::at(4));
        cursors.map(&ChangeSet::delete(6, 2..5));
        assert_eq!(
            positions(&cursors),
            vec![2],
            "both cursors collapse into one"
        );
    }

    #[test]
    fn collapse_to_primary() {
        let mut cursors = Cursors::single(5);
        cursors.push(Cursor::at(1));
        cursors.normalize();
        cursors.collapse_to_primary();
        assert_eq!(positions(&cursors), vec![5]);
    }
}
