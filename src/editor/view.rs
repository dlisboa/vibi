//! A view: a window onto a document, with its own cursors and scroll
//! position.
//!
//! The view area includes the status line in its last row. Phase 2 adds
//! more views (splits). Several views can show the same document.

use ropey::Rope;

use super::document::{DocId, Document};
use crate::config::options::{GutterKind, Options};
use crate::core::cursor::Cursors;
use crate::core::position::last_line;
use crate::core::rect::Rect;
use crate::core::width::display_col;
use crate::core::wrap::{WrapConfig, row_index_for_char, wrap_line};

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

    /// The width of the gutter using default gutter layout and `number`.
    pub fn gutter_width(doc: &Document, number: bool) -> u16 {
        let signs = u16::from(!doc.diagnostics.is_empty() || doc.sign_column);
        if !number {
            return signs;
        }
        let digits = (last_line(&doc.text) + 1).to_string().len().max(3);
        u16::try_from(digits + 1).unwrap_or(u16::MAX) + signs
    }

    /// Scroll so that the primary cursor is visible, with `scrolloff`
    /// lines above and below it where the file allows.
    pub fn scroll_to_cursor(
        &mut self,
        text: &Rope,
        scrolloff: usize,
        tab_width: usize,
        gutter: u16,
    ) {
        let opts = Options {
            scrolloff,
            tab_width,
            soft_wrap: false,
            ..Options::default()
        };
        self.scroll_to_cursor_opts(text, &opts, gutter);
    }

    /// Scroll so that the primary cursor is visible, respecting `opts`.
    pub fn scroll_to_cursor_opts(&mut self, text: &Rope, opts: &Options, gutter: u16) {
        let area = self.text_area();
        let pos = self.cursors.primary().pos.min(text.len_chars());
        let line = text.char_to_line(pos).min(last_line(text));
        let height = usize::from(area.h);
        self.scroll_vertical(line, height, opts.scrolloff, last_line(text));
        let body_w = usize::from(area.w.saturating_sub(gutter));
        if opts.soft_wrap {
            self.left_col = 0;
            if height > 0 && body_w > 0 {
                let char_col = pos - text.line_to_char(line);
                let cfg = opts.wrap_config(body_w);
                self.scroll_wrapped_visible(text, line, char_col, height, cfg);
            }
        } else {
            let col = display_col(text, line, pos - text.line_to_char(line), opts.tab_width);
            self.scroll_horizontal(col, body_w);
        }
    }

    /// Advance `top_line` while wrapped rows above `line` push the cursor off
    /// the bottom of the screen.
    fn scroll_wrapped_visible(
        &mut self,
        text: &Rope,
        line: usize,
        char_col: usize,
        height: usize,
        cfg: WrapConfig,
    ) {
        let cursor_rows = wrap_line(text, line, cfg);
        let cursor_sub = row_index_for_char(&cursor_rows, char_col);
        while self.top_line < line {
            let rows_before: usize = (self.top_line..line)
                .map(|l| wrap_line(text, l, cfg).len())
                .sum();
            if rows_before + cursor_sub < height {
                break;
            }
            self.top_line += 1;
        }
    }

    fn scroll_vertical(&mut self, line: usize, height: usize, scrolloff: usize, last: usize) {
        if height == 0 {
            return;
        }
        let so = scrolloff.min((height - 1) / 2);
        if line < self.top_line + so {
            self.top_line = line.saturating_sub(so);
        } else if line + so >= self.top_line + height {
            self.top_line = line + so + 1 - height;
        }
        self.top_line = self.top_line.min(last);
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
