//! The mouse: click, drag and wheel (`Options::mouse`).
//!
//! - A left click gives the focus to the window under the pointer and
//!   puts one cursor on the cell. In a visual mode, the click ends it.
//!   In insert or replace mode, a click in a window whose buffer is not
//!   modifiable ends the insert session first.
//! - A drag from a text cell starts visual mode there, and moves the
//!   cursor to the cell under the pointer.
//! - The wheel scrolls the window under the pointer by `WHEEL_LINES`
//!   lines. It does not move the focus.
//!
//! A popup or the command line owns the mouse while it is open: the app
//! ignores mouse events then.

use ropey::Rope;

use super::App;
use crate::commands::scroll::scroll_lines;
use crate::core::position::{clamp_normal, last_line};
use crate::core::width::char_col_at_display;
use crate::core::wrap::{WrapConfig, char_col_at_row_x, wrap_line};
use crate::editor::Editor;
use crate::editor::mode::{Mode, VisualKind};
use crate::editor::view::{View, ViewId};
use crate::input::mouse::{MouseEvent, MouseKind};
use crate::term::backend::Backend;

/// Lines that one wheel step scrolls.
const WHEEL_LINES: usize = 3;

/// Where a drag started: the window and the char index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DragStart {
    view: ViewId,
    pos: usize,
}

impl<B: Backend> App<B> {
    /// Handle one mouse event.
    pub(super) fn on_mouse(&mut self, event: MouseEvent) {
        if !self.editor.config.options.mouse
            || !self.layers.is_empty()
            || self.editor.mode == Mode::Command
            || self.editor.confirm.is_some()
        {
            return;
        }
        let Some(id) = view_at(&self.editor, event.x, event.y) else {
            return;
        };
        match event.kind {
            MouseKind::Down => self.click(id, event),
            MouseKind::Drag => self.drag(event),
            MouseKind::Up => self.drag_start = None,
            MouseKind::ScrollUp => scroll_lines(&mut self.editor, id, WHEEL_LINES, false),
            MouseKind::ScrollDown => scroll_lines(&mut self.editor, id, WHEEL_LINES, true),
        }
    }

    fn click(&mut self, id: ViewId, event: MouseEvent) {
        self.drag_start = None;
        if self.ends_insert(id) {
            self.editor.exit_insert();
            self.finish_change();
        }
        self.editor.set_focus(id);
        let Some(pos) = text_pos(&self.editor, id, event.x, event.y) else {
            return;
        };
        if matches!(self.editor.mode, Mode::Visual(_)) {
            self.editor.mode = Mode::Normal;
        }
        let insert = matches!(self.editor.mode, Mode::Insert | Mode::Replace);
        let view = self.editor.views.get_mut(&id).expect("view_at found it");
        let doc = &self.editor.docs[&view.doc];
        let pos = if insert {
            pos
        } else {
            clamp_normal(&doc.text, pos)
        };
        view.cursors = crate::core::cursor::Cursors::single(pos);
        self.drag_start = Some(DragStart { view: id, pos });
    }

    /// True if a click in window `id` must end insert or replace mode:
    /// the window shows a buffer that is not modifiable.
    fn ends_insert(&self, id: ViewId) -> bool {
        matches!(self.editor.mode, Mode::Insert | Mode::Replace)
            && self
                .editor
                .views
                .get(&id)
                .and_then(|v| self.editor.docs.get(&v.doc))
                .is_some_and(|d| !d.modifiable)
    }

    fn drag(&mut self, event: MouseEvent) {
        let Some(start) = self.drag_start else {
            return;
        };
        if matches!(self.editor.mode, Mode::Insert | Mode::Replace) {
            return;
        }
        let Some(pos) = text_pos(&self.editor, start.view, event.x, event.y) else {
            return;
        };
        self.editor.mode = Mode::Visual(VisualKind::Char);
        let view = self.editor.views.get_mut(&start.view).expect("drag view");
        let doc = &self.editor.docs[&view.doc];
        let cursor = view.cursors.primary_mut();
        cursor.anchor = Some(start.pos);
        cursor.pos = clamp_normal(&doc.text, pos);
        cursor.want_col = None;
    }
}

/// The window that holds the cell `(x, y)`.
fn view_at(editor: &Editor, x: u16, y: u16) -> Option<ViewId> {
    editor
        .views
        .values()
        .find(|v| {
            let a = v.area;
            x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h
        })
        .map(|v| v.id)
}

/// The char index under the cell `(x, y)` of window `id`, or `None` for a
/// cell outside the text: the gutter or the status line. A cell below the
/// last line gives the last line, and a cell past a line end gives the end
/// of that line.
pub fn text_pos(editor: &Editor, id: ViewId, x: u16, y: u16) -> Option<usize> {
    let view = editor.views.get(&id)?;
    let doc = editor.docs.get(&view.doc)?;
    let opts = &editor.config.options;
    let (_, body) = view
        .text_area()
        .split_left(View::gutter_width_for(doc, opts));
    if y < body.y || y >= body.y + body.h || x < body.x || x >= body.x + body.w {
        return None;
    }
    let row = usize::from(y - body.y);
    let col = usize::from(x - body.x);
    let text = &doc.text;
    if opts.soft_wrap {
        let cfg = opts.wrap_config(usize::from(body.w));
        return Some(wrapped_pos(text, view.top_line, row, col, cfg));
    }
    let line = (view.top_line + row).min(last_line(text));
    let chars = char_col_at_display(text, line, view.left_col + col, opts.tab_width);
    Some(text.line_to_char(line) + chars)
}

/// The char index under screen row `row`, body column `col` of a wrapped view,
/// using the shared `core::wrap` layout.
fn wrapped_pos(text: &Rope, top_line: usize, row: usize, col: usize, cfg: WrapConfig) -> usize {
    let mut line = top_line;
    let mut left = row;
    let last = last_line(text);
    loop {
        let rows = wrap_line(text, line, cfg);
        if left < rows.len() || line >= last {
            let sub = left.min(rows.len() - 1);
            let char_col = char_col_at_row_x(text, line, &rows, sub, col, cfg.tab_width);
            return text.line_to_char(line) + char_col;
        }
        left -= rows.len();
        line += 1;
    }
}
