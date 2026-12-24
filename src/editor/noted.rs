//! A value that undo and redo give back.
//!
//! Each edit maps the marks and the last selection. A map through a delete
//! and then through its undo loses the place: all the chars of the deleted
//! text come back at one point.
//!
//! ```text
//!   ab␊cd␊    a mark on `d`: 4
//!   ab␊       after `dd`: 3
//!   ab␊cd␊    after `u`: the map cannot tell if it was on `c` or on `d`
//! ```
//!
//! Thus a `Noted` value is noted at each revision of the history before an
//! edit leaves it. An undo or a redo that goes back to a noted revision
//! restores the value.

use std::collections::BTreeMap;

use crate::core::history::History;

/// A value with its older values. See the module doc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Noted<T> {
    /// The value at the current text.
    pub now: T,
    /// The value at each revision that `note` saw.
    notes: BTreeMap<usize, T>,
}

impl<T: Clone> Noted<T> {
    /// A value that is set at the current text. It has no older values: the
    /// place that it had before is not its own.
    pub fn new(now: T) -> Self {
        Self {
            now,
            notes: BTreeMap::new(),
        }
    }

    /// Note the value at the current revision. Call this before an edit, an
    /// undo or a redo. Between two revisions, it does nothing.
    pub fn note(&mut self, history: &History) {
        if !history.has_open_changes() {
            self.notes.insert(history.revision(), self.now.clone());
        }
    }

    /// The history went to another revision. Use the value noted there.
    pub fn restore(&mut self, history: &History) {
        if let Some(value) = self.notes.get(&history.revision()) {
            self.now = value.clone();
        }
    }
}
