//! Scroll commands: `<C-d> <C-u> <C-f> <C-b> <C-e> <C-y> zz zt zb`.
//!
//! A scroll command moves the view first (`View::top_line`). Then
//! `keep_cursor_in_band` moves the cursor into the visible rows, with
//! `scrolloff` rows of margin, as vi does. If the cursor stayed outside,
//! `Editor::prepare_frame` would scroll the view back to it.

use super::Context;
use crate::command;
use crate::core::motion::{Motion, MotionCtx, apply_motion};
use crate::core::position::last_line;
use crate::editor::Editor;
use crate::editor::view::ViewId;

command!(
    scroll_half_down,
    "Scroll down half a screen; the cursor moves too (<C-d>)",
    |cx| {
        let n = cx.count.unwrap_or_else(|| (height(cx.editor) / 2).max(1));
        if cursor_line(cx.editor) < last_line(&cx.editor.current().1.text) {
            scroll_with_cursor(cx, n, true);
        }
    }
);

command!(
    scroll_half_up,
    "Scroll up half a screen; the cursor moves too (<C-u>)",
    |cx| {
        let n = cx.count.unwrap_or_else(|| (height(cx.editor) / 2).max(1));
        scroll_with_cursor(cx, n, false);
    }
);

command!(scroll_page_down, "Scroll down one screen (<C-f>)", |cx| {
    let n = height(cx.editor).saturating_sub(2).max(1) * cx.count_or(1);
    scroll_with_cursor(cx, n, true);
});

command!(scroll_page_up, "Scroll up one screen (<C-b>)", |cx| {
    let n = height(cx.editor).saturating_sub(2).max(1) * cx.count_or(1);
    scroll_with_cursor(cx, n, false);
});

command!(
    scroll_line_down,
    "Scroll the view down; the cursor stays if it can (<C-e>)",
    |cx| {
        move_top(cx.editor, cx.count_or(1), true);
        keep_cursor_in_band(cx.editor);
    }
);

command!(
    scroll_line_up,
    "Scroll the view up; the cursor stays if it can (<C-y>)",
    |cx| {
        move_top(cx.editor, cx.count_or(1), false);
        keep_cursor_in_band(cx.editor);
    }
);

command!(
    scroll_cursor_center,
    "Scroll so that the cursor line is in the middle (zz)",
    |cx| {
        cx.editor.center_focused();
    }
);

command!(
    scroll_cursor_top,
    "Scroll so that the cursor line is at the top (zt)",
    |cx| {
        let line = cursor_line(cx.editor);
        let so = scrolloff(cx.editor);
        cx.editor.current_mut().0.top_line = line.saturating_sub(so);
    }
);

command!(
    scroll_cursor_bottom,
    "Scroll so that the cursor line is at the bottom (zb)",
    |cx| {
        let line = cursor_line(cx.editor);
        let (h, so) = (height(cx.editor), scrolloff(cx.editor));
        cx.editor.current_mut().0.top_line = (line + so + 1).saturating_sub(h);
    }
);

/// Scroll view `id` by `n` lines for the mouse wheel, and keep its cursor
/// in the visible rows. The focus does not change.
pub fn scroll_lines(editor: &mut Editor, id: ViewId, n: usize, down: bool) {
    let focus = std::mem::replace(&mut editor.focus, id);
    move_top(editor, n, down);
    keep_cursor_in_band(editor);
    editor.focus = focus;
}

/// Move the view and the cursor by `n` lines.
fn scroll_with_cursor(cx: &mut Context, n: usize, down: bool) {
    move_top(cx.editor, n, down);
    move_cursor_lines(cx.editor, n, down);
    keep_cursor_in_band(cx.editor);
}

/// The number of text rows in the focused view.
fn height(editor: &Editor) -> usize {
    usize::from(editor.current().0.text_area().h)
}

/// The scrolloff for a view of `height` rows: never more than half of it.
fn scrolloff(editor: &Editor) -> usize {
    editor
        .config
        .options
        .scrolloff
        .min(height(editor).saturating_sub(1) / 2)
}

fn cursor_line(editor: &Editor) -> usize {
    let (view, doc) = editor.current();
    doc.text
        .char_to_line(view.cursors.primary().pos.min(doc.text.len_chars()))
        .min(last_line(&doc.text))
}

/// Move `top_line` by `n` lines, inside the file.
fn move_top(editor: &mut Editor, n: usize, down: bool) {
    let (view, doc) = editor.current_mut();
    let last = last_line(&doc.text);
    view.top_line = if down {
        view.top_line.saturating_add(n).min(last)
    } else {
        view.top_line.saturating_sub(n)
    };
}

/// Move the primary cursor by `n` lines and keep its display column.
fn move_cursor_lines(editor: &mut Editor, n: usize, down: bool) {
    if n == 0 {
        return;
    }
    let tab_width = editor.doc_tab_width(editor.current().1);
    let ctx = MotionCtx {
        tab_width,
        ..MotionCtx::default()
    };
    let (view, doc) = editor.current_mut();
    let cursor = view.cursors.primary_mut();
    let motion = if down { Motion::Down } else { Motion::Up };
    if let Some(result) = apply_motion(&doc.text, cursor, motion, Some(n), &ctx) {
        cursor.pos = result.pos;
        cursor.want_col = result.want_col;
    }
}

/// Move the cursor into the visible rows, with `scrolloff` rows of margin
/// where the file allows it.
fn keep_cursor_in_band(editor: &mut Editor) {
    let (h, so) = (height(editor), scrolloff(editor));
    if h == 0 {
        return;
    }
    let (view, doc) = editor.current();
    let (top, last) = (view.top_line, last_line(&doc.text));
    let low = if top == 0 { 0 } else { top + so };
    let high = if top + h > last {
        last
    } else {
        top + h - 1 - so
    };
    let line = cursor_line(editor);
    let target = line.clamp(low.min(high), high);
    if target != line {
        move_cursor_lines(editor, target.abs_diff(line), target > line);
    }
}
