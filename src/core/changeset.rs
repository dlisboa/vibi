//! Changesets: one value that describes one edit to the whole document.
//!
//! A `ChangeSet` is a list of ops that walks the whole document from
//! start to end. Each op keeps, removes or adds text at the current point:
//!
//! ```text
//! before:  h e l l o ␣ w o r l d
//!          └Retain 6─┘└Del 5──┘ +Insert "rust"
//! after:   h e l l o ␣ r u s t
//! ```
//!
//! All edits in vibi go through this type. One value gives three things:
//!
//! - `apply` changes the rope;
//! - `invert` gives the undo record;
//! - `map_pos` moves every other position (cursors, marks, diagnostics)
//!   to its new place.
//!
//! An edit at several cursors is one `ChangeSet`, built with `from_edits`.
//! See `docs/rope.md` §6 "Changesets" for diagrams.
//!
//! The ops have a canonical form, kept by `push`: no zero-length ops, no
//! two adjacent ops of the same kind, and in a gap a `Delete` comes before
//! an `Insert`. With this form, equal edits give equal changesets.

use std::ops::Range;

use ropey::Rope;

/// One step of a `ChangeSet`. Lengths count chars.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// Keep the next `n` chars.
    Retain(usize),
    /// Remove the next `n` chars.
    Delete(usize),
    /// Add this text at the current point.
    Insert(String),
}

/// One edit for `ChangeSet::from_edits`: replace the chars in
/// `start..end` with `text`. `None` and an empty range are both allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// The first char to replace.
    pub start: usize,
    /// The char after the last char to replace.
    pub end: usize,
    /// The new text, or `None` for a pure delete.
    pub text: Option<String>,
}

impl Edit {
    /// Insert `text` at char index `at`.
    pub fn insert(at: usize, text: impl Into<String>) -> Self {
        Self::replace(at..at, text)
    }

    /// Delete the chars in `range`.
    pub fn delete(range: Range<usize>) -> Self {
        Self {
            start: range.start,
            end: range.end,
            text: None,
        }
    }

    /// Replace the chars in `range` with `text`.
    pub fn replace(range: Range<usize>, text: impl Into<String>) -> Self {
        Self {
            start: range.start,
            end: range.end,
            text: Some(text.into()),
        }
    }

    /// True if the edit changes `text`: the new chars differ from the old.
    pub fn changes(&self, text: &Rope) -> bool {
        text.slice(self.start..self.end) != self.text.as_deref().unwrap_or("")
    }
}

/// Where each of `edits` starts in the new text. The edits must be sorted
/// and must not overlap, as for `ChangeSet::from_edits`.
///
/// A `ChangeSet` cannot give this. Two edits that touch are one delete and
/// one insert there, so `map_pos` puts their starts at the same place:
///
/// ```text
/// aab    replace 0..1 with x, 1..2 with x    starts 0 and 1
/// xxb    Delete 2, Insert "xx", Retain 1     map_pos: 0 and 0
/// ```
pub fn new_starts(edits: &[Edit]) -> Vec<usize> {
    let (mut inserted, mut deleted) = (0, 0);
    let new_start = |edit: &Edit| {
        let start = edit.start + inserted - deleted;
        inserted += edit.text.as_ref().map_or(0, |text| text.chars().count());
        deleted += edit.end - edit.start;
        start
    };
    edits.iter().map(new_start).collect()
}

/// Which side of an insert a position goes to, when the insert is at that
/// exact position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Assoc {
    /// Stay before the inserted text.
    Before,
    /// Move after the inserted text.
    After,
    /// The position is the start of a line. Move after the last line break
    /// of the inserted text, or stay before a text without one. In a text
    /// that is replaced, keep the distance from its start, but do not go
    /// past the end of the new text.
    LineStart,
    /// The position is in a line, after its start. Stay before the inserted
    /// text. In a text that is replaced, the rule of `LineStart`.
    InLine,
}

/// A complete edit of a document. See the module doc.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChangeSet {
    ops: Vec<Op>,
    len_before: usize,
    len_after: usize,
}

impl ChangeSet {
    /// A changeset with no ops, for a document of length 0.
    fn empty() -> Self {
        Self::default()
    }

    /// A changeset that keeps all `len` chars and changes nothing.
    pub fn identity(len: usize) -> Self {
        let mut cs = Self::empty();
        cs.push(Op::Retain(len));
        cs
    }

    /// Build one changeset from several edits on a document of `len` chars.
    ///
    /// The edits must be sorted by `start`, must not overlap, and must be
    /// inside the document. This is the form that multiple cursors produce.
    ///
    /// # Panics
    ///
    /// Panics if the edits are not sorted, overlap, or go past `len`.
    pub fn from_edits(len: usize, edits: impl IntoIterator<Item = Edit>) -> Self {
        let mut cs = Self::empty();
        let mut pos = 0;
        for edit in edits {
            assert!(
                pos <= edit.start && edit.start <= edit.end && edit.end <= len,
                "edits must be sorted, must not overlap and must be inside the text"
            );
            cs.push(Op::Retain(edit.start - pos));
            cs.push(Op::Delete(edit.end - edit.start));
            if let Some(text) = edit.text {
                cs.push(Op::Insert(text));
            }
            pos = edit.end;
        }
        cs.push(Op::Retain(len - pos));
        cs
    }

    /// Insert `text` at char index `at`.
    pub fn insert(len: usize, at: usize, text: &str) -> Self {
        Self::replace(len, at..at, text)
    }

    /// Delete the chars in `range`.
    pub fn delete(len: usize, range: Range<usize>) -> Self {
        Self::from_edits(len, [Edit::delete(range)])
    }

    /// Replace the chars in `range` with `text`.
    pub fn replace(len: usize, range: Range<usize>, text: &str) -> Self {
        Self::from_edits(len, [Edit::replace(range, text)])
    }

    /// The ops, in canonical form.
    pub fn ops(&self) -> &[Op] {
        &self.ops
    }

    /// The length in chars of the document before the change.
    pub fn len_before(&self) -> usize {
        self.len_before
    }

    /// The length in chars of the document after the change.
    pub fn len_after(&self) -> usize {
        self.len_after
    }

    /// The position of the first change, in the old text. `None` if the
    /// changeset changes nothing.
    pub fn first_change(&self) -> Option<usize> {
        let mut pos = 0;
        for op in &self.ops {
            match op {
                Op::Retain(n) => pos += n,
                Op::Delete(_) | Op::Insert(_) => return Some(pos),
            }
        }
        None
    }

    /// The changed parts of the new text, in order. An insert gives the
    /// range of its text. A delete with no insert gives an empty range at
    /// the gap.
    pub fn changed_ranges(&self) -> Vec<Range<usize>> {
        let mut ranges: Vec<Range<usize>> = Vec::new();
        let mut new = 0;
        for op in &self.ops {
            match op {
                Op::Retain(n) => new += n,
                Op::Delete(_) => ranges.push(new..new),
                Op::Insert(s) => {
                    let end = new + s.chars().count();
                    match ranges.last_mut() {
                        Some(last) if last.end == new => last.end = end,
                        _ => ranges.push(new..end),
                    }
                    new = end;
                }
            }
        }
        ranges
    }

    /// True if the changeset changes nothing.
    pub fn is_empty(&self) -> bool {
        self.ops.iter().all(|op| matches!(op, Op::Retain(_)))
    }

    /// Add `op` at the end, and keep the canonical form (see module doc).
    fn push(&mut self, op: Op) {
        match &op {
            Op::Retain(0) | Op::Delete(0) => return,
            Op::Insert(s) if s.is_empty() => return,
            Op::Retain(n) => {
                self.len_before += n;
                self.len_after += n;
            }
            Op::Delete(n) => self.len_before += n,
            Op::Insert(s) => self.len_after += s.chars().count(),
        }
        if matches!(op, Op::Delete(_)) && matches!(self.ops.last(), Some(Op::Insert(_))) {
            let insert = self.ops.pop().expect("last op is an Insert");
            self.merge_or_push(op);
            self.ops.push(insert);
        } else {
            self.merge_or_push(op);
        }
    }

    /// Merge `op` into the last op if they have the same kind, else append.
    fn merge_or_push(&mut self, op: Op) {
        match (self.ops.last_mut(), op) {
            (Some(Op::Retain(a)), Op::Retain(b)) | (Some(Op::Delete(a)), Op::Delete(b)) => *a += b,
            (Some(Op::Insert(a)), Op::Insert(b)) => a.push_str(&b),
            (_, op) => self.ops.push(op),
        }
    }

    /// Apply the change to `text`. `text` must have `len_before` chars.
    pub fn apply(&self, text: &mut Rope) {
        debug_assert_eq!(
            text.len_chars(),
            self.len_before,
            "changeset is for another text"
        );
        let mut pos = 0;
        for op in &self.ops {
            match op {
                Op::Retain(n) => pos += n,
                Op::Delete(n) => text.remove(pos..pos + n),
                Op::Insert(s) => {
                    text.insert(pos, s);
                    pos += s.chars().count();
                }
            }
        }
    }

    /// The changeset that undoes this one. `original` is the text before
    /// this change was applied: the inverse needs the deleted text.
    #[must_use]
    pub fn invert(&self, original: &Rope) -> ChangeSet {
        let mut inverse = Self::empty();
        let mut pos = 0;
        for op in &self.ops {
            match op {
                Op::Retain(n) => {
                    inverse.push(Op::Retain(*n));
                    pos += n;
                }
                Op::Delete(n) => {
                    inverse.push(Op::Insert(original.slice(pos..pos + n).to_string()));
                    pos += n;
                }
                Op::Insert(s) => inverse.push(Op::Delete(s.chars().count())),
            }
        }
        inverse
    }

    /// Where the char index `pos` of the old text is in the new text.
    ///
    /// - A position in a retained range moves by the size of the changes
    ///   before it.
    /// - A position in a deleted range moves to the end of that range. Then
    ///   it maps like a position at the gap.
    /// - At an insert, `assoc` selects the side.
    /// - `Assoc::LineStart` and `Assoc::InLine` have a rule for a position
    ///   in or after a replaced range also: it does not go to the gap.
    pub fn map_pos(&self, pos: usize, assoc: Assoc) -> usize {
        let mut pos = pos.min(self.len_before);
        // The distance of `pos` from the start of the delete that holds it,
        // or `usize::MAX` at the end of a delete.
        let mut offset = None;
        let (mut old, mut new) = (0, 0);
        for op in &self.ops {
            match op {
                Op::Retain(n) => {
                    if pos < old + n {
                        return new + (pos - old);
                    }
                    old += n;
                    new += n;
                }
                Op::Delete(n) => {
                    let end = old + n;
                    if (old..end).contains(&pos) {
                        offset = Some(pos - old);
                        pos = end;
                    } else if pos == end {
                        offset = Some(usize::MAX);
                    }
                    old = end;
                }
                Op::Insert(s) => {
                    let len = s.chars().count();
                    if pos == old
                        && let Some(place) = place_in(s, len, assoc, offset)
                    {
                        return new + place;
                    }
                    new += len;
                }
            }
        }
        new
    }
}

/// The place in `text`, an insert of `len` chars, of a position at that
/// insert. `offset` is the distance of the position from the start of the
/// text that the insert replaces, if there is one. `None` means after the
/// insert.
fn place_in(text: &str, len: usize, assoc: Assoc, offset: Option<usize>) -> Option<usize> {
    match (assoc, offset) {
        (Assoc::After, _) => None,
        (Assoc::LineStart | Assoc::InLine, Some(offset)) => Some(offset.min(len)),
        (Assoc::LineStart, None) => {
            let line_start = text.rfind('\n').map_or(0, |byte| byte + 1);
            Some(text[..line_start].chars().count())
        }
        (Assoc::Before | Assoc::InLine, _) => Some(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ropey::Rope;

    fn applied(text: &str, cs: &ChangeSet) -> String {
        let mut rope = Rope::from_str(text);
        cs.apply(&mut rope);
        rope.to_string()
    }

    fn edit(start: usize, end: usize, text: Option<&str>) -> Edit {
        Edit {
            start,
            end,
            text: text.map(str::to_string),
        }
    }

    #[test]
    fn insert_apply() {
        let cs = ChangeSet::insert(5, 5, "!");
        assert_eq!(applied("hello", &cs), "hello!");
        assert_eq!(cs.len_before(), 5);
        assert_eq!(cs.len_after(), 6);
    }

    #[test]
    fn delete_apply() {
        let cs = ChangeSet::delete(5, 1..3);
        assert_eq!(applied("hello", &cs), "hlo");
        assert_eq!(cs.len_after(), 3);
    }

    #[test]
    fn replace_apply_with_multibyte() {
        let cs = ChangeSet::replace(4, 1..3, "日本語");
        assert_eq!(applied("aébc", &cs), "a日本語c");
    }

    #[test]
    fn multi_edit_apply() {
        let edits = [
            edit(0, 1, Some("X")),
            edit(3, 3, Some("YY")),
            edit(4, 6, None),
        ];
        let cs = ChangeSet::from_edits(6, edits);
        assert_eq!(applied("abcdef", &cs), "XbcYYd");
    }

    #[test]
    fn new_starts_of_edits_that_touch() {
        let same_len = [edit(0, 1, Some("x")), edit(1, 2, Some("x"))];
        assert_eq!(new_starts(&same_len), vec![0, 1]);
        let longer = [
            edit(0, 1, Some("xé")),
            edit(1, 1, Some("(")),
            edit(1, 3, None),
        ];
        assert_eq!(new_starts(&longer), vec![0, 2, 3]);
        let deletes = [edit(2, 4, None), edit(4, 5, None), edit(7, 7, Some("y"))];
        assert_eq!(new_starts(&deletes), vec![2, 2, 4]);
    }

    #[test]
    fn invert_restores_original() {
        let original = "abcdef";
        let cases = [
            ChangeSet::insert(6, 2, "123"),
            ChangeSet::delete(6, 1..4),
            ChangeSet::from_edits(6, [edit(0, 2, Some("Z")), edit(4, 4, Some("Q"))]),
        ];
        for cs in cases {
            let mut rope = Rope::from_str(original);
            let inverse = cs.invert(&rope);
            cs.apply(&mut rope);
            inverse.apply(&mut rope);
            assert_eq!(rope.to_string(), original);
        }
    }

    #[test]
    fn map_pos_after_insert_before_pos() {
        let cs = ChangeSet::insert(6, 1, "XY");
        assert_eq!(cs.map_pos(3, Assoc::Before), 5);
        assert_eq!(cs.map_pos(0, Assoc::After), 0);
    }

    #[test]
    fn map_pos_inside_deleted_range_collapses_to_start() {
        let cs = ChangeSet::delete(6, 1..4);
        assert_eq!(cs.map_pos(2, Assoc::Before), 1);
        assert_eq!(cs.map_pos(4, Assoc::Before), 1);
        assert_eq!(cs.map_pos(5, Assoc::Before), 2);
    }

    #[test]
    fn assoc_before_vs_after_at_insert_point() {
        let cs = ChangeSet::insert(5, 2, "XY");
        assert_eq!(cs.map_pos(2, Assoc::Before), 2);
        assert_eq!(cs.map_pos(2, Assoc::After), 4);
    }

    #[test]
    fn map_pos_in_replaced_range_with_after_goes_past_insert() {
        let cs = ChangeSet::replace(6, 1..3, "XYZ");
        assert_eq!(cs.map_pos(2, Assoc::Before), 1);
        assert_eq!(cs.map_pos(2, Assoc::After), 4);
    }

    #[test]
    fn map_pos_of_a_line_start_at_an_insert() {
        let map = |text| ChangeSet::insert(5, 2, text).map_pos(2, Assoc::LineStart);
        assert_eq!(map("XY"), 2);
        assert_eq!(map("X\n"), 4);
        assert_eq!(map("é\nXY"), 4);
    }

    #[test]
    fn map_pos_of_a_line_start_in_replaced_text() {
        let cs = ChangeSet::replace(8, 1..5, "XYZ");
        let map = |pos| cs.map_pos(pos, Assoc::LineStart);
        assert_eq!([0, 1, 2, 3].map(map), [0, 1, 2, 3]);
        assert_eq!([4, 5, 6].map(map), [4, 4, 5]);
        let longer = ChangeSet::replace(8, 1..3, "UVWXYZ");
        assert_eq!(longer.map_pos(3, Assoc::LineStart), 7);
        let delete = ChangeSet::delete(6, 1..4);
        assert_eq!(delete.map_pos(2, Assoc::LineStart), 1);
    }

    #[test]
    fn map_pos_in_a_line_stays_before_an_insert_and_keeps_its_place() {
        let insert = ChangeSet::insert(5, 2, "X\n");
        assert_eq!(insert.map_pos(2, Assoc::InLine), 2);
        let replace = ChangeSet::replace(8, 1..5, "XYZ");
        let map = |pos| replace.map_pos(pos, Assoc::InLine);
        assert_eq!([1, 2, 4, 5, 6].map(map), [1, 2, 4, 4, 5]);
    }

    #[test]
    fn map_pos_at_end_of_text() {
        let cs = ChangeSet::insert(3, 0, "ab");
        assert_eq!(cs.map_pos(3, Assoc::Before), 5);
    }

    #[test]
    fn ops_are_merged_and_empty_ops_dropped() {
        let mut cs = ChangeSet::empty();
        cs.push(Op::Retain(1));
        cs.push(Op::Retain(1));
        cs.push(Op::Insert(String::new()));
        cs.push(Op::Delete(0));
        cs.push(Op::Insert("a".into()));
        cs.push(Op::Insert("b".into()));
        assert_eq!(cs.ops(), &[Op::Retain(2), Op::Insert("ab".into())]);
    }

    #[test]
    fn delete_after_insert_is_reordered() {
        let mut cs = ChangeSet::empty();
        cs.push(Op::Insert("x".into()));
        cs.push(Op::Delete(2));
        assert_eq!(cs.ops(), &[Op::Delete(2), Op::Insert("x".into())]);
    }

    #[test]
    fn changed_ranges_are_in_the_new_text() {
        let cs = ChangeSet::from_edits(
            8,
            [
                edit(0, 1, Some("XY")),
                edit(3, 5, None),
                edit(6, 6, Some("Z")),
            ],
        );
        assert_eq!(applied("abcdefgh", &cs), "XYbcfZgh");
        assert_eq!(cs.changed_ranges(), vec![0..2, 4..4, 5..6]);
        assert_eq!(
            ChangeSet::identity(3).changed_ranges(),
            Vec::<Range<usize>>::new()
        );
    }

    #[test]
    fn identity_is_empty() {
        assert!(ChangeSet::identity(4).is_empty());
        assert!(ChangeSet::from_edits(4, []).is_empty());
        assert!(!ChangeSet::insert(4, 0, "a").is_empty());
    }
}
