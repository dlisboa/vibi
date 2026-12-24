//! The last visual selection of a document, for `gv`.
//!
//! Each end is a line and a column, as in Vim. An edit above an end moves
//! its line. The column does not change, also when the line becomes
//! shorter: `gv` then uses the end of the line. If `J` joins the line to
//! the line above, the column counts from the place of the join.
//!
//! ```text
//!   foo␊xxxxxxbar␊    V on `r`: line 1, column 8
//!   foo␊bar␊          after :%s/x//g: line 1, column 8 → the `␊`
//! ```
//!
//! The column that `j` and `k` aim for is kept too. After `$` it is "the end
//! of each line": a block is then as wide as its longest line.
//!
//! The lines are kept as the char index of their start, and each edit maps
//! that index (`Document::apply`). A map through a delete and then through
//! its undo loses the place: the two ends come back at the same point.
//! Thus the selection notes its lines at each revision of the history
//! before an edit leaves it. An undo or a redo that goes back to a noted
//! revision restores its lines.

use std::collections::BTreeMap;

use ropey::Rope;

use crate::core::changeset::{Assoc, ChangeSet};
use crate::core::cursor::Cursor;
use crate::core::history::History;
use crate::core::position::{char_to_pos, last_line, line_end_char, visible_line};
use crate::core::selection::VisualKind;

/// The last visual selection of a document. See the module doc. The arrays
/// hold the anchor and then the head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastVisual {
    /// The visual mode.
    pub kind: VisualKind,
    cols: [usize; 2],
    /// `Cursor::want_col` of the head.
    want_col: Option<usize>,
    /// The char index of the start of each line. After a join, it is not at
    /// the start of a line.
    lines: [usize; 2],
    /// `lines` at each revision that `note` saw.
    noted: BTreeMap<usize, [usize; 2]>,
}

impl LastVisual {
    /// The selection of `cursor` on `text`.
    pub fn new(kind: VisualKind, cursor: &Cursor, text: &Rope) -> Self {
        let ends = [cursor.anchor.unwrap_or(cursor.pos), cursor.pos].map(|p| char_to_pos(text, p));
        Self {
            kind,
            cols: ends.map(|end| end.col),
            want_col: cursor.want_col,
            lines: ends.map(|end| text.line_to_char(end.line)),
            noted: BTreeMap::new(),
        }
    }

    /// Note the lines at the current revision. Call this before an edit, an
    /// undo or a redo. Between two revisions, it does nothing.
    pub fn note(&mut self, history: &History) {
        if !history.has_open_changes() {
            self.noted.insert(history.revision(), self.lines);
        }
    }

    /// Map the lines through an edit.
    pub fn map(&mut self, cs: &ChangeSet) {
        self.lines = self.lines.map(|line| cs.map_pos(line, Assoc::LineStart));
    }

    /// The history went to another revision. Use the lines noted there.
    pub fn restore(&mut self, history: &History) {
        if let Some(lines) = self.noted.get(&history.revision()) {
            self.lines = *lines;
        }
    }

    /// The same line numbers and columns on `new`, which replaces the text
    /// `old` and its history (`:e!`).
    #[must_use]
    pub fn reloaded(&self, old: &Rope, new: &Rope) -> Self {
        let same_line = |line| new.line_to_char(visible_line(old, line).min(last_line(new)));
        Self {
            kind: self.kind,
            cols: self.cols,
            want_col: self.want_col,
            lines: self.lines.map(same_line),
            noted: BTreeMap::new(),
        }
    }

    /// The cursor that has this selection on `text`. `None` if its lines
    /// were the last ones and are deleted.
    pub fn cursor(&self, text: &Rope) -> Option<Cursor> {
        let len = text.len_chars();
        if len > 0 && self.lines.iter().all(|&line| line >= len) {
            return None;
        }
        let end = |i: usize| {
            let line = visible_line(text, self.lines[i]);
            let start = if self.lines[i] < len {
                self.lines[i]
            } else {
                text.line_to_char(line)
            };
            (start + self.cols[i]).min(line_end_char(text, line))
        };
        Some(Cursor {
            pos: end(1),
            anchor: Some(end(0)),
            want_col: self.want_col,
        })
    }
}
