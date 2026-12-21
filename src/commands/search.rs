//! Search commands: `/` and `?` (with `<CR>` in the command line), `n`, `N`.
//!
//! `submit` stores the search and runs it. After an operator
//! (`d/foo<CR>`), the operator runs with `Motion::SearchNext`. Alone, the
//! search moves the cursor with `jump`, which also sets the messages:
//! "search hit BOTTOM, continuing at TOP" and "E486: Pattern not found".

use super::Operator;
use super::operators::operate;
use crate::command;
use crate::core::cursor::Cursor;
use crate::core::motion::Motion;
use crate::core::position::clamp_normal;
use crate::core::search::{Match, Pattern, find};
use crate::editor::{Editor, SearchState};

command!(
    search_next,
    "Go to the next match of the last search (n)",
    |cx| {
        jump(cx.editor, false, cx.count_or(1));
    }
);

command!(
    search_prev,
    "Go to the previous match of the last search (N)",
    |cx| {
        jump(cx.editor, true, cx.count_or(1));
    }
);

command!(
    search_word_forward,
    "Search forward for the word under the cursor (*)",
    |cx| {
        search_word(cx.editor, true, cx.count_or(1));
    }
);

command!(
    search_word_backward,
    "Search backward for the word under the cursor (#)",
    |cx| {
        search_word(cx.editor, false, cx.count_or(1));
    }
);

/// Run a search typed in the command line. `text` empty means "the last
/// search again", as in vi.
pub fn submit(
    editor: &mut Editor,
    text: &str,
    forward: bool,
    operator: Option<Operator>,
    count: Option<usize>,
) {
    editor.search_preview = None;
    if !text.is_empty() {
        match Pattern::new(text) {
            Ok(pattern) => {
                editor.registers.last_search = text.to_string();
                editor.search = Some(SearchState { pattern, forward });
            }
            Err(message) => return editor.set_error(message),
        }
    } else if let Some(search) = editor.search.as_mut() {
        search.forward = forward;
    }
    editor.hlsearch = true;
    match operator {
        Some(op) if op != Operator::Yank && !editor.check_modifiable() => {}
        Some(op) => {
            if pattern_exists(editor) {
                operate(editor, op, Motion::SearchNext { reverse: false }, count);
            }
        }
        None => jump(editor, false, count.unwrap_or(1)),
    }
}

/// Incremental search: while the user types, show the first match from
/// `origin` (the cursor before the search started) and highlight all
/// matches. Nothing is stored until `<CR>`.
pub fn preview(editor: &mut Editor, text: &str, forward: bool, origin: usize) {
    let pattern = (!text.is_empty())
        .then(|| Pattern::new(text).ok())
        .flatten();
    let found = pattern
        .as_ref()
        .and_then(|p| step_match(&editor.current().1.text, p, origin, forward));
    editor.search_preview = pattern;
    let (view, doc) = editor.current_mut();
    let pos = found.map_or(origin, |m| m.start);
    *view.cursors.primary_mut() = Cursor::at(clamp_normal(&doc.text, pos));
}

/// `*` and `#`: search for the whole word under (or after) the cursor,
/// case-sensitive.
fn search_word(editor: &mut Editor, forward: bool, count: usize) {
    let (view, doc) = editor.current();
    let Some(word) = word_at(&doc.text, view.cursors.primary().pos) else {
        return editor.set_error("E348: No string under cursor");
    };
    let source = format!("\\<{word}\\>\\C");
    if let Ok(pattern) = Pattern::new(&source) {
        editor.registers.last_search.clone_from(&source);
        editor.search = Some(SearchState { pattern, forward });
        editor.hlsearch = true;
        jump(editor, false, count);
    }
}

/// The word under the cursor, or the first word after it on the line.
fn word_at(text: &ropey::Rope, pos: usize) -> Option<String> {
    let line = text.char_to_line(pos.min(text.len_chars()));
    let end = crate::core::position::line_end_char(text, line);
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut start = (pos..end).find(|&i| is_word(text.char(i)))?;
    while start > text.line_to_char(line) && is_word(text.char(start - 1)) {
        start -= 1;
    }
    let stop = (start..end)
        .find(|&i| !is_word(text.char(i)))
        .unwrap_or(end);
    Some(regex_escape(&text.slice(start..stop).to_string()))
}

/// Escape regex meta chars. A word has none, but a word with Unicode
/// letters stays as it is.
fn regex_escape(s: &str) -> String {
    s.chars().fold(String::new(), |mut out, c| {
        if "\\.+*?()|[]{}^$".contains(c) {
            out.push('\\');
        }
        out.push(c);
        out
    })
}

/// True if the last search matches anywhere. Else show E486 or E35.
fn pattern_exists(editor: &mut Editor) -> bool {
    let Some(search) = editor.search.clone() else {
        editor.set_error("E35: No previous regular expression");
        return false;
    };
    let found = find(&editor.current().1.text, &search.pattern, 0, true, true).is_some();
    if !found {
        editor.set_error(format!(
            "E486: Pattern not found: {}",
            search.pattern.source()
        ));
    }
    found
}

/// Find the next match from `pos`. If a forward match starts on a line
/// ending that clamps back to `pos`, advance past it so `n` does not stall.
fn step_match(text: &ropey::Rope, pattern: &Pattern, pos: usize, forward: bool) -> Option<Match> {
    let m = find(text, pattern, pos, forward, true)?;
    if forward && !m.wrapped && m.start > pos && clamp_normal(text, m.start) == pos {
        return find(text, pattern, m.start, true, true);
    }
    Some(m)
}

/// Move the primary cursor to the `count`-th next match. `reverse` is for
/// `N`. Show a message when the search wraps or finds nothing.
fn jump(editor: &mut Editor, reverse: bool, count: usize) {
    let Some(search) = editor.search.clone() else {
        editor.set_error("E35: No previous regular expression");
        return;
    };
    let forward = search.forward != reverse;
    let (view, doc) = editor.current();
    let mut pos = view.cursors.primary().pos;
    let mut wrapped = false;
    for _ in 0..count {
        let Some(m) = step_match(&doc.text, &search.pattern, pos, forward) else {
            editor.set_error(format!(
                "E486: Pattern not found: {}",
                search.pattern.source()
            ));
            return;
        };
        wrapped |= m.wrapped;
        pos = m.start;
    }
    editor.message = None;
    editor.hlsearch = true;
    editor.push_jump();
    if wrapped {
        let text = if forward {
            "search hit BOTTOM, continuing at TOP"
        } else {
            "search hit TOP, continuing at BOTTOM"
        };
        editor.set_warning(text);
    }
    let (view, doc) = editor.current_mut();
    *view.cursors.primary_mut() = Cursor::at(clamp_normal(&doc.text, pos));
}
