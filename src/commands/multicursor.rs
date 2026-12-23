//! Commands that add and remove cursors.
//!
//! | Key | Action |
//! |---|---|
//! | `<C-n>` | normal mode: select the word under the cursor; visual mode: add the next match |
//! | `<C-x>` | visual mode: skip the newest match, take the next one |
//! | `<C-p>` | visual mode: remove the newest selection |
//! | `<A-n>`, `gC` | select every match of the word under the cursor |
//! | `<A-j>`, `<A-k>` | add a cursor below or above the primary cursor |
//! | `<A-,>` | remove the primary cursor |
//! | `<Esc>` | normal mode: keep only the primary cursor |
//!
//! The pattern of `<C-n>` is kept in `Editor::multi_pattern`: the whole
//! word if it came from normal mode, else the selected text.

use crate::command;
use crate::core::cursor::Cursor;
use crate::core::motion::{Motion, MotionCtx, apply_motion};
use crate::core::search::{Pattern, find, matches_in_line};
use crate::core::textobject::word_at;
use crate::editor::Editor;
use crate::editor::mode::{Mode, VisualKind};

command!(
    select_word_or_next,
    "Select the word, or add a selection at the next match (<C-n>)",
    |cx| {
        if matches!(cx.editor.mode, Mode::Visual(_)) {
            add_next_match(cx.editor);
        } else {
            select_word(cx.editor);
        }
    }
);

command!(
    skip_match,
    "Skip the newest match and select the next one (<C-x>)",
    |cx| {
        let (view, _) = cx.editor.current_mut();
        if view.cursors.len() > 1 {
            let from = view.cursors.primary().range().1;
            view.cursors.remove_primary();
            add_match_after(cx.editor, from);
        }
    }
);

command!(
    remove_last_selection,
    "Remove the newest selection (<C-p>)",
    |cx| {
        cx.editor.current_mut().0.cursors.remove_primary();
    }
);

command!(
    select_all_matches,
    "Select every match of the word under the cursor (<A-n>, gC)",
    |cx| {
        select_all(cx.editor);
    }
);

command!(
    add_cursor_below,
    "Add a cursor on the line below (<A-j>)",
    |cx| {
        add_vertical(cx.editor, Motion::Down, cx.count_or(1));
    }
);

command!(
    add_cursor_above,
    "Add a cursor on the line above (<A-k>)",
    |cx| {
        add_vertical(cx.editor, Motion::Up, cx.count_or(1));
    }
);

command!(
    remove_primary_cursor,
    "Remove the primary cursor (<A-,>)",
    |cx| {
        cx.editor.current_mut().0.cursors.remove_primary();
    }
);

/// `<C-n>` in normal mode: select the word, in charwise visual mode.
fn select_word(editor: &mut Editor) {
    let (view, doc) = editor.current();
    let Some(word) = word_at(&doc.text, view.cursors.primary().pos) else {
        return editor.set_error("E348: No string under cursor");
    };
    editor.multi_pattern = Pattern::whole_word(&doc.text.slice(word.clone()).to_string()).ok();
    let (view, _) = editor.current_mut();
    view.cursors.collapse_to_primary();
    *view.cursors.primary_mut() = Cursor {
        pos: word.end - 1,
        anchor: Some(word.start),
        want_col: None,
    };
    editor.mode = Mode::Visual(VisualKind::Char);
}

/// `<C-n>` in visual mode: add a selection at the next match after the
/// last selection.
fn add_next_match(editor: &mut Editor) {
    if editor.multi_pattern.is_none() {
        let (view, doc) = editor.current();
        let (start, end) = view.cursors.primary().range();
        let text = doc
            .text
            .slice(start..end.min(doc.text.len_chars()))
            .to_string();
        editor.multi_pattern = Pattern::literal(&text).ok();
    }
    let from = editor
        .current()
        .0
        .cursors
        .iter()
        .map(|c| c.range().1)
        .max()
        .unwrap_or(0);
    add_match_after(editor, from);
}

/// Add a selection at the first match that starts at or after `from`
/// (wrapping), unless that match is already selected.
fn add_match_after(editor: &mut Editor, from: usize) {
    let Some(pattern) = editor.multi_pattern.clone() else {
        return;
    };
    let (view, doc) = editor.current();
    let found = find(&doc.text, &pattern, from.saturating_sub(1), true, true);
    let Some(m) = found.filter(|m| m.end > m.start) else {
        return editor.set_error("No more matches");
    };
    if view.cursors.iter().any(|c| c.range().0 == m.start) {
        return editor.set_info("No more matches");
    }
    let (view, _) = editor.current_mut();
    view.cursors.push_primary(Cursor {
        pos: m.end - 1,
        anchor: Some(m.start),
        want_col: None,
    });
    view.cursors.normalize();
}

/// `<A-n>`: a selection at every match of the word under the cursor.
fn select_all(editor: &mut Editor) {
    let (view, doc) = editor.current();
    let Some(word) = word_at(&doc.text, view.cursors.primary().pos) else {
        return editor.set_error("E348: No string under cursor");
    };
    let Ok(pattern) = Pattern::whole_word(&doc.text.slice(word.clone()).to_string()) else {
        return;
    };
    let (view, doc) = editor.current_mut();
    let matches: Vec<(usize, usize)> = (0..doc.text.len_lines())
        .flat_map(|l| matches_in_line(&doc.text, l, &pattern))
        .collect();
    for (s, e) in &matches {
        let cursor = Cursor {
            pos: e - 1,
            anchor: Some(*s),
            want_col: None,
        };
        if *s == word.start {
            view.cursors.push_primary(cursor);
        } else {
            view.cursors.push(cursor);
        }
    }
    let primary = *view.cursors.primary();
    view.cursors.collapse_to_primary();
    for (s, e) in matches.into_iter().filter(|(s, _)| *s != word.start) {
        view.cursors.push(Cursor {
            pos: e - 1,
            anchor: Some(s),
            want_col: None,
        });
    }
    *view.cursors.primary_mut() = primary;
    view.cursors.normalize();
    editor.multi_pattern = Some(pattern);
    editor.mode = Mode::Visual(VisualKind::Char);
}

/// `<A-j>`, `<A-k>`: add a cursor `n` lines below or above the primary
/// cursor, in the same display column. It becomes the primary cursor.
fn add_vertical(editor: &mut Editor, motion: Motion, n: usize) {
    let tab_width = editor.doc_tab_width(editor.current().1);
    let ctx = MotionCtx {
        tab_width,
        ..MotionCtx::default()
    };
    let (view, doc) = editor.current_mut();
    let primary = *view.cursors.primary();
    let Some(result) = apply_motion(&doc.text, &primary, motion, Some(n), &ctx) else {
        editor.failed = true;
        return;
    };
    view.cursors.push_primary(Cursor {
        pos: result.pos,
        anchor: None,
        want_col: result.want_col,
    });
    view.cursors.normalize();
}
