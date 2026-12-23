//! Insert mode: the commands that enter it, and the keys inside it.
//!
//! An insert session starts with `i a I A o O` (or `c`) and ends with
//! `<Esc>`. `begin_insert` opens a history step. Each typed key applies a
//! changeset that joins that step, so one `u` reverts the whole session.
//! `finish_insert` runs on `<Esc>`: it repeats the typed text for a count
//! (`3ihi<Esc>`), then `Editor::exit_insert` closes the step.
//!
//! Each edit is built with `ChangeSet::from_edits` from all cursors, so the
//! same code types at several cursors (Phase 2C).

use super::{Context, first_non_blank_at};
use crate::command;
use crate::core::autopair::{self, Act};
use crate::core::changeset::{ChangeSet, Edit};
use crate::core::chars::{CharClass, char_class};
use crate::core::comment::{self, CommentAction};
use crate::core::cursor::Cursor;
use crate::core::indent::{self, IndentRules};
use crate::core::motion::{Motion, MotionCtx, apply_motion};
use crate::core::position::{last_line, line_end_char, line_len_no_eol};
use crate::core::width::display_col;
use crate::editor::document::Document;
use crate::editor::language::indent_rules;
use crate::editor::mode::Mode;
use crate::editor::{Editor, InsertSession};

command!(insert_before, "Insert before the cursor (i)", |cx| {
    begin_insert(cx.editor, cx.count_or(1), String::new());
});

command!(insert_after, "Insert after the cursor (a)", |cx| {
    move_each(cx.editor, |text, pos| {
        let line = text.char_to_line(pos);
        (pos + usize::from(line_len_no_eol(text, line) > 0)).min(line_end_char(text, line))
    });
    begin_insert(cx.editor, cx.count_or(1), String::new());
});

command!(
    insert_line_start,
    "Insert before the first non-blank char of the line (I)",
    |cx| {
        move_each(cx.editor, first_non_blank_at);
        begin_insert(cx.editor, cx.count_or(1), String::new());
    }
);

command!(insert_line_end, "Insert at the end of the line (A)", |cx| {
    move_each(cx.editor, |text, pos| {
        line_end_char(text, text.char_to_line(pos))
    });
    begin_insert(cx.editor, cx.count_or(1), String::new());
});

command!(
    open_below,
    "Open a new line below, with the same indent, and insert (o)",
    |cx| {
        open_line(cx, true);
    }
);

command!(
    open_above,
    "Open a new line above, with the same indent, and insert (O)",
    |cx| {
        open_line(cx, false);
    }
);

command!(
    insert_newline,
    "Insert a line break, auto-indent, and continue comments",
    |cx| {
        do_newline(cx.editor);
    }
);

command!(
    delete_backward,
    "Delete the char before the cursor; at column 0, join the lines",
    |cx| {
        let pairs = cx.editor.config.options.autopairs;
        edit_each(cx.editor, |text, pos| {
            // Between `(` and `)`, delete both.
            let both = pairs && autopair::between_pair(text, pos);
            (pos > 0).then(|| Edit {
                start: pos - 1,
                end: pos + usize::from(both),
                text: None,
            })
        });
        if let Some(session) = cx.editor.insert.as_mut() {
            session.typed.pop();
        }
    }
);

command!(delete_forward, "Delete the char under the cursor", |cx| {
    edit_each(cx.editor, |text, pos| {
        (pos < text.len_chars()).then(|| Edit {
            start: pos,
            end: pos + 1,
            text: None,
        })
    });
});

command!(
    insert_tab,
    "Insert spaces to the next tab stop, or a tab",
    |cx| {
        let doc = cx.editor.current().1;
        let tab_width = cx.editor.doc_tab_width(doc);
        let language = doc.language_before(cx.editor.current().0.cursors.primary().pos);
        let indent_width = doc.effective_indent_width_for(&cx.editor.config.options, language);
        let expand_tab = doc.effective_expand_tab_for(&cx.editor.config.options, language);
        edit_each(cx.editor, |text, pos| {
            let line = text.char_to_line(pos);
            let col = display_col(text, line, pos - text.line_to_char(line), tab_width);
            let s = if expand_tab {
                " ".repeat(indent_width - col % indent_width)
            } else {
                "\t".to_string()
            };
            Some(Edit {
                start: pos,
                end: pos,
                text: Some(s),
            })
        });
    }
);

command!(
    delete_word_backward,
    "Delete the word before the cursor",
    |cx| {
        edit_each(cx.editor, |text, pos| {
            let start = word_start_before(text, pos);
            (start < pos).then_some(Edit {
                start,
                end: pos,
                text: None,
            })
        });
    }
);

command!(
    delete_to_line_start,
    "Delete from the start of the line to the cursor",
    |cx| {
        edit_each(cx.editor, |text, pos| {
            let start = text.line_to_char(text.char_to_line(pos));
            (start < pos).then_some(Edit {
                start,
                end: pos,
                text: None,
            })
        });
    }
);

command!(move_left, "Move left in insert mode", |cx| {
    move_each(cx.editor, |text, pos| {
        pos.saturating_sub(1)
            .max(text.line_to_char(text.char_to_line(pos)))
    });
});

command!(
    move_right,
    "Move right in insert mode, up to the end of the line",
    |cx| {
        move_each(cx.editor, |text, pos| {
            (pos + 1).min(line_end_char(text, text.char_to_line(pos)))
        });
    }
);

command!(move_up, "Move up in insert mode", |cx| {
    move_vertical(cx.editor, Motion::Up);
});

command!(move_down, "Move down in insert mode", |cx| {
    move_vertical(cx.editor, Motion::Down);
});

command!(
    move_line_start,
    "Move to the start of the line in insert mode",
    |cx| {
        move_each(cx.editor, |text, pos| {
            text.line_to_char(text.char_to_line(pos))
        });
    }
);

command!(
    move_line_end,
    "Move to the end of the line in insert mode",
    |cx| {
        move_each(cx.editor, |text, pos| {
            line_end_char(text, text.char_to_line(pos))
        });
    }
);

/// Enter insert mode: start a history session (one undo step until
/// `<Esc>`) and an insert session.
pub fn begin_insert(editor: &mut Editor, count: usize, repeat_prefix: String) {
    let (view, doc) = editor.current_mut();
    doc.history.begin_session(&view.cursors);
    editor.mode = Mode::Insert;
    editor.insert = Some(InsertSession {
        count,
        repeat_prefix,
        typed: String::new(),
        collapse_on_exit: false,
    });
}

/// Type `s` at each cursor. Each cursor ends after the text.
pub fn insert_text(editor: &mut Editor, s: &str) {
    edit_each(editor, |_, pos| {
        Some(Edit {
            start: pos,
            end: pos,
            text: Some(s.to_string()),
        })
    });
}

/// Type the char `c` at each cursor. With `Options::autopairs`, an opening
/// bracket or quote also inserts its partner, and a closing char moves over
/// the partner (`core::autopair`). A closing bracket on an indented blank
/// line aligns with its matching opener. Each cursor decides for itself.
pub fn type_char(editor: &mut Editor, c: char) {
    let rules = rules_at_cursors(editor);
    if !editor.config.options.autopairs {
        edit_each(editor, |text, pos| {
            Some(plain_char_edit(text, pos, c, rules.at(pos)))
        });
        maybe_auto_wrap(editor, c);
        return;
    }
    let acts = type_char_autopair(editor, c, &rules);
    if acts.iter().any(|a| !matches!(a, Act::Jump(_))) {
        maybe_auto_wrap(editor, c);
    }
}

/// The indent rules of the language at each cursor, by position.
struct CursorRules(Vec<(usize, IndentRules)>);

impl CursorRules {
    fn at(&self, pos: usize) -> IndentRules {
        (self.0.iter().find(|(p, _)| *p == pos)).map_or_else(IndentRules::default, |r| r.1)
    }
}

fn rules_at_cursors(editor: &Editor) -> CursorRules {
    let (view, doc) = editor.current();
    let rules = view.cursors.iter().map(|c| {
        let pos = c.pos.min(doc.text.len_chars());
        (pos, indent_rules(doc.language_before(pos)))
    });
    CursorRules(rules.collect())
}

/// Apply one typed char with autopair decisions and cursor adjustments.
fn type_char_autopair(editor: &mut Editor, c: char, rules: &CursorRules) -> Vec<Act> {
    let (view, doc) = editor.current_mut();
    let acts: Vec<Act> = view
        .cursors
        .iter()
        .map(|cur| autopair::decide(&doc.text, cur.pos.min(doc.text.len_chars()), c))
        .collect();
    edit_each(editor, |text, pos| match autopair::decide(text, pos, c) {
        Act::Jump(_) => None,
        Act::Pair(close) => Some(Edit {
            start: pos,
            end: pos,
            text: Some(format!("{c}{close}")),
        }),
        Act::Plain => Some(plain_char_edit(text, pos, c, rules.at(pos))),
    });
    finish_pair_acts(editor, c, &acts);
    acts
}

/// Insert `c` at `pos`, dedenting a closing bracket on an indented blank line.
fn plain_char_edit(text: &ropey::Rope, pos: usize, c: char, rules: IndentRules) -> Edit {
    indent::closing_dedent(text, pos, c, rules).unwrap_or_else(|| Edit {
        start: pos,
        end: pos,
        text: Some(c.to_string()),
    })
}

/// Adjust cursors and `InsertSession::typed` after `type_char` applies autopairs.
fn finish_pair_acts(editor: &mut Editor, c: char, acts: &[Act]) {
    let (view, _) = editor.current_mut();
    for (cursor, act) in view.cursors.iter_mut().zip(acts) {
        match *act {
            Act::Pair(_) => cursor.pos -= 1,
            Act::Jump(n) => cursor.pos += n,
            Act::Plain => {}
        }
        cursor.want_col = None;
    }
    if let Some(session) = editor.insert.as_mut() {
        match acts.first() {
            Some(Act::Pair(_)) => {
                session.typed.pop();
            }
            Some(Act::Jump(_)) => session.typed.push(c),
            _ => {}
        }
    }
}

/// Hard-wrap each cursor's line when `auto_wrap` is on, `text_width` is set,
/// and typing a non-whitespace char pushes the cursor past it.
fn maybe_auto_wrap(editor: &mut Editor, c: char) {
    if c.is_whitespace() || !editor.config.options.auto_wrap {
        return;
    }
    let Some(width) = editor.config.options.text_width else {
        return;
    };
    let tab_width = editor.doc_tab_width(editor.current().1);
    let (view, doc) = editor.current_mut();
    let lang = doc.language_before(view.cursors.primary().pos);
    let cfg = crate::core::reflow::ReflowConfig {
        width,
        tab_width,
        markdown: lang == Some("markdown"),
    };
    let comments_only = lang.is_some_and(|l| l != "markdown");
    let mut edits: Vec<(usize, Edit)> = view
        .cursors
        .iter()
        .filter_map(|cur| {
            let pos = cur.pos.min(doc.text.len_chars());
            let line = doc.text.char_to_line(pos);
            crate::core::reflow::auto_wrap_edit(&doc.text, pos, cfg, comments_only)
                .map(|edit| (line, edit))
        })
        .collect();
    edits.sort_by_key(|(line, e)| (*line, e.start));
    edits.dedup_by(|later, earlier| later.0 == earlier.0 || later.1.start < earlier.1.end);
    let edits: Vec<Edit> = edits.into_iter().map(|(_, e)| e).collect();
    if edits.is_empty() {
        return;
    }
    doc.apply(
        ChangeSet::from_edits(doc.text.len_chars(), edits),
        &mut view.cursors,
    );
    keep_cursor_line_real(editor);
}

/// On `<Esc>`: insert the typed text `count - 1` more times. The caller
/// then runs `Editor::exit_insert`. Return true if the caller must then
/// keep only the primary cursor (block `I` and `A`).
pub fn finish_insert(editor: &mut Editor) -> bool {
    let Some(session) = editor.insert.take() else {
        return false;
    };
    editor.registers.last_insert.clone_from(&session.typed);
    if session.count > 1 && !session.typed.is_empty() {
        let once = format!("{}{}", session.repeat_prefix, session.typed);
        insert_text(editor, &once.repeat(session.count - 1));
        editor.insert = None;
    }
    session.collapse_on_exit
}

/// A paste: in insert mode, type the text; in normal mode, insert it
/// before the cursor as one change, and put the cursor on its last char.
pub fn paste_text(editor: &mut Editor, s: &str) {
    if s.is_empty() {
        return;
    }
    if editor.mode == Mode::Insert {
        insert_text(editor, s);
        return;
    }
    let (view, doc) = editor.current_mut();
    let pos = view.cursors.primary().pos.min(doc.text.len_chars());
    doc.apply(
        ChangeSet::insert(doc.text.len_chars(), pos, s),
        &mut view.cursors,
    );
    let end = pos + s.chars().count() - 1;
    *view.cursors.primary_mut() = Cursor::at(crate::core::position::clamp_normal(&doc.text, end));
}

/// `o` and `O`: insert a line break with auto-indent or comment prefix,
/// then enter insert mode on the new line.
fn open_line(cx: &mut Context, below: bool) {
    let (view, doc) = cx.editor.current();
    let line = doc
        .text
        .char_to_line(view.cursors.primary().pos.min(doc.text.len_chars()))
        .min(last_line(&doc.text));
    // `o` types after the line, `O` types before its first char.
    let language = if below {
        doc.language_before(line_end_char(&doc.text, line))
    } else {
        doc.line_language(line)
    };
    let style = cx.editor.indent_style(doc, language);
    let (view, doc) = cx.editor.current_mut();
    let text = &doc.text;
    let prefix = open_prefix(doc, line, below, &style.unit, style.rules);
    // The line break and the typed text are one step: start the session
    // before the change. `begin_insert` then finds the session open.
    doc.history.begin_session(&view.cursors);
    let (at, insert, cursor) = if below {
        let at = line_end_char(text, line);
        (at, format!("\n{prefix}"), at + 1 + prefix.chars().count())
    } else {
        let at = text.line_to_char(line);
        (at, format!("{prefix}\n"), at + prefix.chars().count())
    };
    doc.apply(
        ChangeSet::insert(text.len_chars(), at, &insert),
        &mut view.cursors,
    );
    *view.cursors.primary_mut() = Cursor::at(cursor);
    begin_insert(cx.editor, cx.count.unwrap_or(1), format!("\n{prefix}"));
    keep_cursor_line_real(cx.editor);
}

/// Prefix for `o` (`below`) or `O`: comment continuation when on a comment
/// line outside a string literal, else syntax-aware block indent.
fn open_prefix(doc: &Document, line: usize, below: bool, unit: &str, rules: IndentRules) -> String {
    let check_pos = if below {
        line_end_char(&doc.text, line)
    } else {
        doc.text.line_to_char(line)
    };
    if !doc.is_in_string(check_pos) {
        let comment = if below {
            comment::on_open_below(&doc.text, line, rules.comments)
        } else {
            comment::on_open_above(&doc.text, line, rules.comments)
        };
        if let Some(prefix) = comment {
            return prefix;
        }
    }
    let tree = if below {
        crate::editor::indent::after_break(doc, check_pos, unit)
    } else {
        crate::editor::indent::above(doc, line, unit)
    };
    tree.unwrap_or_else(|| {
        if below {
            indent::open_below_indent(&doc.text, line, unit, rules)
        } else {
            indent::open_above_indent(&doc.text, line, unit, rules)
        }
    })
}

/// `<CR>` in insert mode: continue or strip comments, expand bracket pairs
/// (`{|}`), or indent after block openers at each cursor.
fn do_newline(editor: &mut Editor) {
    let (view, doc) = editor.current();
    let primary_idx = view.cursors.primary_index();
    let planned: Vec<(Edit, usize, String)> = view
        .cursors
        .iter()
        .map(|c| {
            let pos = c.pos.min(doc.text.len_chars());
            let style = editor.indent_style(doc, doc.language_before(pos));
            newline_plan(doc, pos, &style.unit, style.rules)
        })
        .collect();
    let typed = planned.get(primary_idx).map(|p| p.2.clone());
    let backs: Vec<usize> = planned.iter().map(|p| p.1).collect();
    let mut edits: Vec<Edit> = planned.into_iter().map(|p| p.0).collect();
    edits.sort_by_key(|e| e.start);
    edits.dedup_by(|later, earlier| later.start < earlier.end);
    let (view, doc) = editor.current_mut();
    doc.apply(
        ChangeSet::from_edits(doc.text.len_chars(), edits),
        &mut view.cursors,
    );
    for (cursor, back) in view.cursors.iter_mut().zip(backs) {
        cursor.pos = cursor.pos.saturating_sub(back);
        cursor.want_col = None;
    }
    if let (Some(session), Some(typed)) = (editor.insert.as_mut(), typed) {
        session.typed.push_str(&typed);
    }
    keep_cursor_line_real(editor);
}

/// Build `(edit, cursor_back, session_text)` for `<CR>` at `pos`.
fn newline_plan(
    doc: &Document,
    pos: usize,
    unit: &str,
    rules: IndentRules,
) -> (Edit, usize, String) {
    if !doc.is_in_string(pos)
        && let Some(action) = comment::on_newline(&doc.text, pos, rules.comments)
    {
        return match action {
            CommentAction::StripEmpty {
                start,
                end,
                replacement,
            } => (
                Edit {
                    start,
                    end,
                    text: Some(replacement),
                },
                0,
                String::new(),
            ),
            CommentAction::Continue { prefix, tail } => newline_edit(pos, &prefix, tail.as_deref()),
        };
    }
    let (mut prefix, tail) = indent::newline_indent(&doc.text, pos, unit, rules);
    // Between brackets (`{|}`) the rules give both lines.
    if tail.is_none()
        && let Some(tree) = crate::editor::indent::after_break(doc, pos, unit)
    {
        prefix = tree;
    }
    newline_edit(pos, &prefix, tail.as_deref())
}

/// Build the insert edit for `\n{prefix}` with optional `tail` after the cursor.
fn newline_edit(pos: usize, prefix: &str, tail: Option<&str>) -> (Edit, usize, String) {
    let head = format!("\n{prefix}");
    let back = tail.map_or(0, |t| t.chars().count());
    let full = match tail {
        Some(t) => format!("{head}{t}"),
        None => head.clone(),
    };
    (
        Edit {
            start: pos,
            end: pos,
            text: Some(full),
        },
        back,
        head,
    )
}

/// The start of the word before `pos` for `<C-w>`: skip blanks, then one
/// run of chars of the same class. At column 0, the line break before.
fn word_start_before(text: &ropey::Rope, pos: usize) -> usize {
    let line_start = text.line_to_char(text.char_to_line(pos));
    if pos == line_start {
        return pos.saturating_sub(1);
    }
    let mut p = pos;
    while p > line_start && matches!(char_class(text.char(p - 1), false), CharClass::Space) {
        p -= 1;
    }
    if p > line_start {
        let class = char_class(text.char(p - 1), false);
        while p > line_start && char_class(text.char(p - 1), false) == class {
            p -= 1;
        }
    }
    p
}

/// Build one edit at each cursor with `edit`, and apply them as one
/// changeset. Overlapping edits are dropped. The inserted text of the
/// primary cursor is added to the insert session.
fn edit_each(editor: &mut Editor, edit: impl Fn(&ropey::Rope, usize) -> Option<Edit>) {
    let (view, doc) = editor.current_mut();
    let mut edits: Vec<Edit> = view
        .cursors
        .iter()
        .filter_map(|c| edit(&doc.text, c.pos.min(doc.text.len_chars())))
        .collect();
    edits.sort_by_key(|e| e.start);
    edits.dedup_by(|later, earlier| later.start < earlier.end);
    let typed = edit(&doc.text, view.cursors.primary().pos).and_then(|e| e.text);
    if edits.is_empty() {
        return;
    }
    doc.apply(
        ChangeSet::from_edits(doc.text.len_chars(), edits),
        &mut view.cursors,
    );
    if let (Some(session), Some(typed)) = (editor.insert.as_mut(), typed) {
        session.typed.push_str(&typed);
    }
    keep_cursor_line_real(editor);
}

/// A text that ends with `\n` has no visible line after it. If a cursor
/// is there (after `<CR>` at the end of the last line), add one more `\n`
/// behind the cursor, so that the cursor is on a real, numbered line, as
/// in Neovim. This is part of the same history step.
fn keep_cursor_line_real(editor: &mut Editor) {
    let (view, doc) = editor.current_mut();
    let len = doc.text.len_chars();
    if len == 0 || doc.text.char(len - 1) != '\n' || !view.cursors.iter().any(|c| c.pos == len) {
        return;
    }
    let before: Vec<usize> = view.cursors.iter().map(|c| c.pos).collect();
    doc.apply(ChangeSet::insert(len, len, "\n"), &mut view.cursors);
    for (cursor, pos) in view.cursors.iter_mut().zip(before) {
        cursor.pos = pos;
    }
}

/// Move each cursor with `to`.
fn move_each(editor: &mut Editor, to: impl Fn(&ropey::Rope, usize) -> usize) {
    let (view, doc) = editor.current_mut();
    for cursor in view.cursors.iter_mut() {
        cursor.pos = to(&doc.text, cursor.pos.min(doc.text.len_chars()));
        cursor.want_col = None;
    }
    view.cursors.normalize();
}

/// `<Up>` and `<Down>` in insert mode.
fn move_vertical(editor: &mut Editor, motion: Motion) {
    let tab_width = editor.doc_tab_width(editor.current().1);
    let ctx = MotionCtx {
        tab_width,
        ..MotionCtx::default()
    };
    let (view, doc) = editor.current_mut();
    for cursor in view.cursors.iter_mut() {
        if let Some(result) = apply_motion(&doc.text, cursor, motion, None, &ctx) {
            cursor.pos = result.pos;
            cursor.want_col = result.want_col;
        }
    }
    view.cursors.normalize();
}
