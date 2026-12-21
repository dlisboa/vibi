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

/// The word under (or after) the cursor: its range.
fn word_range(editor: &Editor) -> Option<(usize, usize)> {
    let (view, doc) = editor.current();
    let text = &doc.text;
    let pos = view.cursors.primary().pos.min(text.len_chars());
    let line = text.char_to_line(pos);
    let end = crate::core::position::line_end_char(text, line);
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut start = (pos..end).find(|&i| is_word(text.char(i)))?;
    while start > text.line_to_char(line) && is_word(text.char(start - 1)) {
        start -= 1;
    }
    let stop = (start..end)
        .find(|&i| !is_word(text.char(i)))
        .unwrap_or(end);
    Some((start, stop))
}

/// A case-sensitive pattern for `text`, as a whole word if `word`.
fn literal_pattern(text: &str, word: bool) -> Option<Pattern> {
    let escaped: String = text.chars().fold(String::new(), |mut out, c| {
        if "\\.+*?()|[]{}^$".contains(c) {
            out.push('\\');
        }
        out.push(c);
        out
    });
    let source = if word {
        format!("\\<{escaped}\\>\\C")
    } else {
        format!("{escaped}\\C")
    };
    Pattern::new(&source).ok()
}

/// `<C-n>` in normal mode: select the word, in charwise visual mode.
fn select_word(editor: &mut Editor) {
    let Some((start, end)) = word_range(editor) else {
        return editor.set_error("E348: No string under cursor");
    };
    let word = editor.current().1.text.slice(start..end).to_string();
    editor.multi_pattern = literal_pattern(&word, true);
    let (view, _) = editor.current_mut();
    view.cursors.collapse_to_primary();
    *view.cursors.primary_mut() = Cursor {
        pos: end - 1,
        anchor: Some(start),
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
        editor.multi_pattern = literal_pattern(&text, false);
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
    let Some((start, end)) = word_range(editor) else {
        return editor.set_error("E348: No string under cursor");
    };
    let word = editor.current().1.text.slice(start..end).to_string();
    let Some(pattern) = literal_pattern(&word, true) else {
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
        if *s == start {
            view.cursors.push_primary(cursor);
        } else {
            view.cursors.push(cursor);
        }
    }
    let primary = *view.cursors.primary();
    view.cursors.collapse_to_primary();
    for (s, e) in matches.into_iter().filter(|(s, _)| *s != start) {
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
