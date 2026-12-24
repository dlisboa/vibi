//! The marks of a document: `a`–`z`, `A`–`Z`, and the special marks `'`
//! (before the last jump), `.` (the last change), `<` and `>` (the last
//! selection).
//!
//! A mark is a char position. Each edit maps it with `Change::map_mark`, so
//! it stays on its line and at its text. Undo and redo give it the place
//! that it had at that revision (`editor::noted`).

use std::collections::BTreeMap;

use ropey::Rope;

use super::noted::Noted;
use crate::core::change::Change;
use crate::core::history::History;
use crate::core::position::{char_to_pos, last_line, line_end_char};

/// The marks of a document. See the module doc.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Marks(BTreeMap<char, Noted<usize>>);

impl Marks {
    /// Set the mark `name` to the char position `pos`.
    pub fn set(&mut self, name: char, pos: usize) {
        self.0.insert(name, Noted::new(pos));
    }

    /// The position of the mark `name`, if it is set.
    pub fn get(&self, name: char) -> Option<usize> {
        self.0.get(&name).map(|mark| mark.now)
    }

    /// All marks with their positions, in the order of their names.
    pub fn iter(&self) -> impl Iterator<Item = (char, usize)> {
        self.0.iter().map(|(name, mark)| (*name, mark.now))
    }

    /// The same line numbers and columns on `new`, which replaces the text
    /// `old` and its history (`:e!`).
    #[must_use]
    pub fn reloaded(&self, old: &Rope, new: &Rope) -> Self {
        let same_place = |pos: usize| {
            let at = char_to_pos(old, pos.min(old.len_chars()));
            let line = at.line.min(last_line(new));
            (new.line_to_char(line) + at.col).min(line_end_char(new, line))
        };
        let moved = self
            .iter()
            .map(|(name, pos)| (name, Noted::new(same_place(pos))));
        Self(moved.collect())
    }

    /// Map the marks through an edit.
    pub fn map(&mut self, change: &Change) {
        for mark in self.0.values_mut() {
            mark.now = change.map_mark(mark.now);
        }
    }

    /// Note the marks before an edit, an undo or a redo (`Noted::note`).
    pub fn note(&mut self, history: &History) {
        for mark in self.0.values_mut() {
            mark.note(history);
        }
    }

    /// The history went to another revision (`Noted::restore`).
    pub fn restore(&mut self, history: &History) {
        for mark in self.0.values_mut() {
            mark.restore(history);
        }
    }
}
