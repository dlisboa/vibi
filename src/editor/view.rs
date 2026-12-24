//! A view: a window onto a document, with its own cursors and scroll
//! position.
//!
//! The view area includes the status line in its last row. Phase 2 adds
//! more views (splits). Several views can show the same document.

use super::document::{DocId, Document};
use crate::config::options::{GutterKind, Options};
use crate::core::cursor::Cursors;
use crate::core::position::{char_to_pos, last_line, visible_line};
use crate::core::rect::Rect;

/// A unique id for a view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ViewId(pub u32);

/// A window onto a document.
#[derive(Debug, Clone)]
pub struct View {
    /// The id.
    pub id: ViewId,
    /// The document that the view shows.
    pub doc: DocId,
    /// The cursors in this view.
    pub cursors: Cursors,
    /// The first line on the screen.
    pub top_line: usize,
    /// The first display column on the screen (horizontal scroll).
    pub left_col: usize,
    /// The screen area, with the status line in its last row.
    pub area: Rect,
    /// The ranges of `<C-9>`, for `<C-0>` (see `commands::widen`).
    pub widen: WidenStacks,
}

/// The ranges that `<C-9>` passed through, one stack per cursor. The top
/// of each stack is the current selection of its cursor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WidenStacks {
    /// The history revision of the document when the stacks were made.
    pub revision: usize,
    /// One stack of `(start, end)` ranges per cursor.
    pub stacks: Vec<Vec<(usize, usize)>>,
}

impl View {
    /// A view of `doc` with one cursor at the start.
    pub fn new(id: ViewId, doc: DocId) -> Self {
        Self {
            id,
            doc,
            cursors: Cursors::single(0),
            top_line: 0,
            left_col: 0,
            area: Rect::default(),
            widen: WidenStacks::default(),
        }
    }

    /// The area for the text and the gutter: the view area without its
    /// status line.
    pub fn text_area(&self) -> Rect {
        self.area.split_bottom(1).0
    }

    /// The width of one gutter column kind for `doc` and `opts`.
    pub fn gutter_col_width(kind: GutterKind, doc: &Document, opts: &Options) -> u16 {
        match kind {
            GutterKind::Diagnostics => u16::from(!doc.diagnostics.is_empty() || doc.sign_column),
            GutterKind::LineNumbers => {
                if !opts.number && !opts.relative_number {
                    return 0;
                }
                let digits = (last_line(&doc.text) + 1).to_string().len().max(3);
                u16::try_from(digits + 1).unwrap_or(u16::MAX)
            }
            GutterKind::Diff => u16::from(!doc.diff_marks.is_empty()),
            GutterKind::Spacer => 1,
        }
    }

    /// Total width of the configured gutter for `doc` and `opts`.
    pub fn gutter_width_for(doc: &Document, opts: &Options) -> u16 {
        opts.gutters
            .iter()
            .map(|&k| Self::gutter_col_width(k, doc, opts))
            .fold(0u16, u16::saturating_add)
    }

    /// Scroll so that the primary cursor is visible, with `scrolloff` lines
    /// above and below it where the file allows. `doc` is the document of
    /// this view. With `show_hints`, its inlay hints move the cursor column.
    pub fn scroll_to_cursor(&mut self, doc: &Document, opts: &Options, show_hints: bool) {
        let text = &doc.text;
        let area = self.text_area();
        let pos = self.cursors.primary().pos.min(text.len_chars());
        let line = visible_line(text, pos);
        self.scroll_vertical(line, usize::from(area.h), opts.scrolloff, last_line(text));
        if opts.soft_wrap {
            self.left_col = 0;
            self.scroll_wrapped(doc, opts, show_hints);
        } else {
            let col = doc
                .visual_line(line, opts, show_hints)
                .col_of(pos - text.line_to_char(line));
            let gutter = Self::gutter_width_for(doc, opts);
            self.scroll_horizontal(col, usize::from(area.w.saturating_sub(gutter)));
        }
    }

    /// The screen cell of the primary cursor, or `None` if the view does not
    /// show it. `doc` is the document of this view. With `show_hints`, its
    /// inlay hints move the cursor to the right.
    ///
    /// With soft wrap, row `n` of a line starts at display column `n * w`
    /// (ADR 0016). After the last char of a line that fills its last row,
    /// there is no cell for the cursor. Then it is on that last char.
    pub fn cursor_cell(
        &self,
        doc: &Document,
        opts: &Options,
        show_hints: bool,
    ) -> Option<(u16, u16)> {
        let gutter = Self::gutter_width_for(doc, opts);
        let body = self.text_area().split_left(gutter).1;
        let at = char_to_pos(&doc.text, self.cursors.primary().pos);
        let lines_above = at.line.checked_sub(self.top_line)?;
        if body.w == 0 || lines_above >= usize::from(body.h) {
            return None;
        }
        let line = |n| doc.visual_line(n, opts, show_hints);
        let col = line(at.line).col_of(at.col);
        let (row, x) = if opts.soft_wrap {
            let w = usize::from(body.w);
            let above: usize = (self.top_line..at.line).map(|n| line(n).rows(w)).sum();
            let row = (col / w).min(line(at.line).rows(w) - 1);
            (above + row, (col - row * w).min(w - 1))
        } else {
            (lines_above, col.checked_sub(self.left_col)?)
        };
        let (dx, dy) = (u16::try_from(x).ok()?, u16::try_from(row).ok()?);
        (dx < body.w && dy < body.h).then(|| (body.x + dx, body.y + dy))
    }

    fn scroll_vertical(&mut self, line: usize, height: usize, scrolloff: usize, last: usize) {
        if height == 0 {
            return;
        }
        let so = limit_scrolloff(scrolloff, height);
        if line < self.top_line + so {
            self.top_line = line.saturating_sub(so);
        } else if line + so >= self.top_line + height {
            self.top_line = line + so + 1 - height;
        }
        self.top_line = self.top_line.min(last);
    }

    /// With soft wrap, a line can use several rows. Scroll down until the
    /// row of the cursor is in the view, with `scrolloff` rows below it
    /// where the file has them. A cursor past the last row of a line that
    /// is taller than the view stays off the screen.
    fn scroll_wrapped(&mut self, doc: &Document, opts: &Options, show_hints: bool) {
        let area = self.text_area();
        let gutter = Self::gutter_width_for(doc, opts);
        let (width, height) = (area.w.saturating_sub(gutter), usize::from(area.h));
        if width == 0 || height == 0 {
            return;
        }
        let width = usize::from(width);
        let at = char_to_pos(&doc.text, self.cursors.primary().pos);
        let visual = |line| doc.visual_line(line, opts, show_hints);
        let rows = |line| visual(line).rows(width);
        let row = (visual(at.line).col_of(at.col) / width).min(rows(at.line) - 1);
        let so = limit_scrolloff(opts.scrolloff, height);
        let after = at.line + 1..=(at.line + so).min(last_line(&doc.text));
        let below = (rows(at.line) - 1 - row + after.map(rows).sum::<usize>()).min(so);
        let mut above: usize = (self.top_line..at.line).map(rows).sum();
        while self.top_line < at.line && above + row + 1 + below > height {
            above -= rows(self.top_line);
            self.top_line += 1;
        }
    }

    fn scroll_horizontal(&mut self, col: usize, width: usize) {
        if width == 0 {
            return;
        }
        if col < self.left_col {
            self.left_col = col;
        } else if col >= self.left_col + width {
            self.left_col = col + 1 - width;
        }
    }
}

/// `scrolloff` for a view of `height` rows: never more than half of them.
pub fn limit_scrolloff(scrolloff: usize, height: usize) -> usize {
    scrolloff.min(height.saturating_sub(1) / 2)
}
