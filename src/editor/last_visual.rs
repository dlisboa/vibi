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
//! that index (`Document::apply`). Undo and redo give them back
//! (`editor::noted`).

use ropey::Rope;

use super::noted::Noted;
use crate::core::change::Change;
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
    lines: Noted<[usize; 2]>,
}

impl LastVisual {
    /// The selection of `cursor` on `text`.
    pub fn new(kind: VisualKind, cursor: &Cursor, text: &Rope) -> Self {
        let ends = [cursor.anchor.unwrap_or(cursor.pos), cursor.pos].map(|p| char_to_pos(text, p));
        Self {
            kind,
            cols: ends.map(|end| end.col),
            want_col: cursor.want_col,
            lines: Noted::new(ends.map(|end| text.line_to_char(end.line))),
        }
    }

    /// Note the lines before an edit, an undo or a redo (`Noted::note`).
    pub fn note(&mut self, history: &History) {
        self.lines.note(history);
    }

    /// Map the lines through an edit.
    pub fn map(&mut self, change: &Change) {
        self.lines.now = self.lines.now.map(|line| change.map_line_start(line));
    }

    /// The history went to another revision (`Noted::restore`).
    pub fn restore(&mut self, history: &History) {
        self.lines.restore(history);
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
            lines: Noted::new(self.lines.now.map(same_line)),
        }
    }

    /// The cursor that has this selection on `text`. `None` if its lines
    /// were the last ones and are deleted.
    pub fn cursor(&self, text: &Rope) -> Option<Cursor> {
        let len = text.len_chars();
        let lines = self.lines.now;
        if len > 0 && lines.iter().all(|&line| line >= len) {
            return None;
        }
        let end = |i: usize| {
            let line = visible_line(text, lines[i]);
            let start = if lines[i] < len {
                lines[i]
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
