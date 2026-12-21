//! Line commenting: `gcc`.
//!
//! Toggles comments on `count` lines starting at each cursor, using the
//! document's language (`Document::language` and `core::comment`). All
//! edits apply as one changeset, so one `u` undoes the whole toggle.

use ropey::Rope;

use crate::command;
use crate::core::changeset::ChangeSet;
use crate::core::comment::{style_for, toggle_lines_edits};
use crate::core::cursor::Cursors;
use crate::core::position::{clamp_normal, last_line};
use crate::editor::Editor;

command!(toggle_comment, "Toggle line comment (gcc)", |cx| {
    toggle(cx.editor, cx.count_or(1));
});

/// Toggle line comments on `count` lines from each cursor.
fn toggle(editor: &mut Editor, count: usize) {
    let style = editor.current().1.language().and_then(style_for);
    let Some(style) = style else {
        editor.failed = true;
        return editor.set_error("No comment syntax for this buffer");
    };
    let (view, doc) = editor.current_mut();
    let lines = target_lines(&doc.text, &view.cursors, count);
    let edits = toggle_lines_edits(&doc.text, &lines, style);
    if edits.is_empty() {
        return;
    }
    let cs = ChangeSet::from_edits(doc.text.len_chars(), edits);
    doc.history.begin_step(&view.cursors);
    doc.apply(cs, &mut view.cursors);
    for cursor in view.cursors.iter_mut() {
        cursor.pos = clamp_normal(&doc.text, cursor.pos);
    }
    view.cursors.normalize();
    doc.history.end_step(&view.cursors);
}

/// Sorted, unique 0-based lines covered by `count` lines from each cursor.
fn target_lines(text: &Rope, cursors: &Cursors, count: usize) -> Vec<usize> {
    let last = last_line(text);
    let span = count.saturating_sub(1);
    let mut lines: Vec<usize> = cursors
        .iter()
        .flat_map(|c| {
            let start = text.char_to_line(c.pos.min(text.len_chars())).min(last);
            start..=start.saturating_add(span).min(last)
        })
        .collect();
    lines.sort_unstable();
    lines.dedup();
    lines
}
