//! Line commenting: `gcc` in normal mode and `gc` in visual mode.
//!
//! Toggles comments on the target lines with the language of each block
//! of lines (`Document::line_language` and `core::comment`). All edits
//! apply as one changeset, so one `u` undoes the whole toggle.

use ropey::Rope;

use crate::command;
use crate::core::changeset::{ChangeSet, Edit};
use crate::core::comment::{CommentStyle, style_for, toggle_lines_edits};
use crate::core::cursor::{Cursor, Cursors};
use crate::core::position::{clamp_normal, last_line};
use crate::editor::Editor;
use crate::editor::document::Document;

command!(toggle_comment, "Toggle line comment (gcc)", |cx| {
    let (view, doc) = cx.editor.current();
    let lines = target_lines(&doc.text, &view.cursors, cx.count_or(1));
    toggle_lines(cx.editor, &lines, false);
});

command!(
    visual_toggle_comment,
    "Toggle line comment on the selection (gc)",
    |cx| {
        let (view, doc) = cx.editor.current();
        let lines = visual_lines(&doc.text, &view.cursors);
        super::visual::exit(cx.editor);
        toggle_lines(cx.editor, &lines, true);
    }
);

/// Toggle line comments on `lines`. If `move_to_first` is true (visual
/// mode), place a single cursor on the first non-blank char of the first
/// line.
fn toggle_lines(editor: &mut Editor, lines: &[usize], move_to_first: bool) {
    let groups = by_style(editor.current().1, lines);
    if groups.is_empty() {
        editor.failed = true;
        return editor.set_error("No comment syntax for this buffer");
    }
    let (view, doc) = editor.current_mut();
    let mut edits: Vec<Edit> = (groups.iter())
        .flat_map(|(style, lines)| toggle_lines_edits(&doc.text, lines, *style))
        .collect();
    if edits.is_empty() {
        return;
    }
    edits.sort_by_key(|e| e.start);
    let cs = ChangeSet::from_edits(doc.text.len_chars(), edits);
    doc.history.begin_step(&view.cursors);
    doc.apply(cs, &mut view.cursors);
    if move_to_first
        && view.cursors.len() == 1
        && let Some(&first) = lines.first()
    {
        let pos = super::first_non_blank_at(&doc.text, doc.text.line_to_char(first));
        *view.cursors.primary_mut() = Cursor::at(clamp_normal(&doc.text, pos));
    } else {
        for cursor in view.cursors.iter_mut() {
            cursor.pos = clamp_normal(&doc.text, cursor.pos);
        }
        view.cursors.normalize();
    }
    doc.history.end_step(&view.cursors);
}

/// `lines` with the comment style of each. A run of adjacent lines is one
/// block: it takes the style of its first non-blank line, so that a tag
/// and its body get one kind of comment. Lines without a style are left out.
fn by_style(doc: &Document, lines: &[usize]) -> Vec<(CommentStyle, Vec<usize>)> {
    let mut groups: Vec<(CommentStyle, Vec<usize>)> = Vec::new();
    for run in lines.chunk_by(|a, b| a + 1 == *b) {
        let blank = |line: &usize| doc.text.line(*line).chars().all(char::is_whitespace);
        let Some(&first) = run.iter().find(|l| !blank(l)) else {
            continue;
        };
        let Some(style) = doc.line_language(first).and_then(style_for) else {
            continue;
        };
        match groups.iter_mut().find(|(s, _)| *s == style) {
            Some((_, group)) => group.extend_from_slice(run),
            None => groups.push((style, run.to_vec())),
        }
    }
    groups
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

/// Sorted, unique 0-based lines touched by each visual selection.
fn visual_lines(text: &Rope, cursors: &Cursors) -> Vec<usize> {
    let last = last_line(text);
    let len = text.len_chars();
    let mut lines: Vec<usize> = cursors
        .iter()
        .flat_map(|c| {
            let a = text
                .char_to_line(c.anchor.unwrap_or(c.pos).min(len))
                .min(last);
            let b = text.char_to_line(c.pos.min(len)).min(last);
            a.min(b)..=a.max(b)
        })
        .collect();
    lines.sort_unstable();
    lines.dedup();
    lines
}
