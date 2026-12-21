//! The visual modes: `v`, `V`, `<C-v>`, and the operators on a selection.
//!
//! Entering a visual mode sets `Cursor::anchor` to the cursor position.
//! Motions then move the head (`Cursor::pos`). An operator key acts at
//! once on `core::selection::selection_spans`, then visual mode ends.
//!
//! Char and line selections reuse `operators::run_operator`, so `d`, `y`,
//! `c` follow the same rules as with a motion. A block selection has one
//! span per line; its edits are one changeset (`edit_spans`). Block `I`
//! and `A` put one cursor on each line and start insert mode: the typed
//! text appears on all lines at once.

use super::Operator;
use super::insert::begin_insert;
use super::multi_ops::run_ranges;
use super::operators::{OpRange, run_operator, yank_text};
use crate::command;
use crate::core::case::change_case;
use crate::core::changeset::{ChangeSet, Edit};
use crate::core::cursor::{Cursor, Cursors};
use crate::core::position::{clamp_normal, line_end_char};
use crate::core::selection::{Span, VisualKind, block_columns, selection_spans};
use crate::core::textobject::TextObject;
use crate::core::width::char_col_at_display;
use crate::editor::mode::Mode;
use crate::editor::register::{Yank, YankKind};
use crate::editor::{Editor, LastVisual};

command!(visual_char, "Start or end charwise visual mode (v)", |cx| {
    toggle(cx.editor, VisualKind::Char);
});

command!(visual_line, "Start or end linewise visual mode (V)", |cx| {
    toggle(cx.editor, VisualKind::Line);
});

command!(
    visual_block,
    "Start or end blockwise visual mode (<C-v>)",
    |cx| {
        toggle(cx.editor, VisualKind::Block);
    }
);

command!(visual_exit, "Leave visual mode", |cx| {
    exit(cx.editor);
});

command!(
    visual_swap_ends,
    "Go to the other end of the selection (o)",
    |cx| {
        for cursor in cx.editor.current_mut().0.cursors.iter_mut() {
            if let Some(anchor) = cursor.anchor.replace(cursor.pos) {
                cursor.pos = anchor;
                cursor.want_col = None;
            }
        }
    }
);

command!(
    reselect,
    "Select the last visual selection again (gv)",
    |cx| {
        if let Some(last) = cx.editor.last_visual {
            let (view, doc) = cx.editor.current_mut();
            let len = doc.text.len_chars();
            view.cursors = Cursors::single(last.head.min(len));
            view.cursors.primary_mut().anchor = Some(last.anchor.min(len));
            cx.editor.mode = Mode::Visual(last.kind);
        }
    }
);

command!(visual_delete, "Delete the selection", |cx| {
    operator(cx.editor, Operator::Delete);
});

command!(visual_yank, "Yank the selection", |cx| {
    operator(cx.editor, Operator::Yank);
});

command!(visual_change, "Change the selection", |cx| {
    operator(cx.editor, Operator::Change);
});

command!(visual_lower, "Lowercase the selection", |cx| {
    operator(cx.editor, Operator::Lower);
});

command!(visual_upper, "Uppercase the selection", |cx| {
    operator(cx.editor, Operator::Upper);
});

command!(
    visual_toggle_case,
    "Toggle the case of the selection",
    |cx| {
        operator(cx.editor, Operator::ToggleCase);
    }
);

command!(
    visual_replace,
    "Replace each char of the selection with the typed char",
    |cx| {
        if let Some(c) = cx.char_arg {
            let (_, spans) = take_selection(cx.editor);
            let top = spans.first().map_or(0, |s| s.start);
            edit_spans(cx.editor, &spans, |old| {
                Some(old.chars().map(|o| if o == '\n' { o } else { c }).collect())
            });
            set_cursor(cx.editor, top);
        }
    }
);

command!(visual_join, "Join the selected lines", |cx| {
    let (_, spans) = take_selection(cx.editor);
    let text = &cx.editor.current().1.text;
    let (first, last) = match (spans.first(), spans.last()) {
        (Some(a), Some(b)) => (
            text.char_to_line(a.start),
            text.char_to_line(b.end.saturating_sub(1).max(b.start)),
        ),
        _ => return,
    };
    set_cursor(cx.editor, cx.editor.current().1.text.line_to_char(first));
    let mut cx2 = super::Context {
        editor: cx.editor,
        count: Some((last - first + 1).max(2)),
        register: None,
        char_arg: None,
        char_arg2: None,
    };
    (super::edit::join_lines.run)(&mut cx2);
});

command!(
    visual_paste,
    "Replace the selection with the register; the old text goes to the register",
    |cx| {
        let Some(yank) = cx.editor.registers.get(cx.register) else {
            return;
        };
        let (kind, spans) = take_selection(cx.editor);
        let Some(span) = spans.first().copied() else {
            return;
        };
        let (view, doc) = cx.editor.current_mut();
        let old = yank_text(
            &doc.text,
            OpRange {
                start: span.start,
                end: span.end,
                linewise: kind == VisualKind::Line,
            },
        );
        doc.apply(
            ChangeSet::replace(doc.text.len_chars(), span.start..span.end, &yank.text),
            &mut view.cursors,
        );
        let end = span.start + yank.text.chars().count().max(1) - 1;
        *view.cursors.primary_mut() = Cursor::at(clamp_normal(&doc.text, end));
        cx.editor.registers.set(None, old, YankKind::Delete);
    }
);

command!(
    block_insert,
    "Insert before the block on each line (I)",
    |cx| {
        block_cursors(cx.editor, false);
    }
);

command!(
    block_append,
    "Append after the block on each line (A)",
    |cx| {
        block_cursors(cx.editor, true);
    }
);

/// `v`, `V`, `<C-v>`: start that mode, switch to it, or end it.
fn toggle(editor: &mut Editor, kind: VisualKind) {
    match editor.mode {
        Mode::Visual(current) if current == kind => exit(editor),
        Mode::Visual(_) => editor.mode = Mode::Visual(kind),
        _ => {
            for cursor in editor.current_mut().0.cursors.iter_mut() {
                cursor.anchor = Some(cursor.pos);
            }
            editor.mode = Mode::Visual(kind);
        }
    }
}

/// End visual mode: store the selection for `gv`, set the marks `<` and
/// `>` to its start and end, and clear the anchors.
pub fn exit(editor: &mut Editor) {
    if let Mode::Visual(kind) = editor.mode {
        let cursor = *editor.current().0.cursors.primary();
        let anchor = cursor.anchor.unwrap_or(cursor.pos);
        editor.last_visual = Some(LastVisual {
            kind,
            anchor,
            head: cursor.pos,
        });
        let marks = &mut editor.current_mut().1.marks;
        marks.insert('<', anchor.min(cursor.pos));
        marks.insert('>', anchor.max(cursor.pos));
    }
    for cursor in editor.current_mut().0.cursors.iter_mut() {
        cursor.anchor = None;
    }
    editor.mode = Mode::Normal;
}

/// The selection of the primary cursor, then leave visual mode.
fn take_selection(editor: &mut Editor) -> (VisualKind, Vec<Span>) {
    let kind = match editor.mode {
        Mode::Visual(kind) => kind,
        _ => VisualKind::Char,
    };
    let (view, doc) = editor.current();
    let tab = doc.effective_tab_width(&editor.config.options);
    let spans = selection_spans(&doc.text, view.cursors.primary(), kind, tab);
    exit(editor);
    (kind, spans)
}

/// Run an operator on the selection.
/// A char or line selection: one range for each cursor.
fn operator(editor: &mut Editor, op: Operator) {
    if editor.mode == Mode::Visual(VisualKind::Block) {
        let (_, spans) = take_selection(editor);
        return block_operator(editor, op, &spans);
    }
    let ranges = selection_ranges(editor);
    exit(editor);
    run_ranges(editor, op, ranges);
}

/// The range of each cursor's selection, with a flag for the primary one.
pub(super) fn selection_ranges(editor: &Editor) -> Vec<(OpRange, bool)> {
    let kind = match editor.mode {
        Mode::Visual(kind) => kind,
        _ => VisualKind::Char,
    };
    let (view, doc) = editor.current();
    let tab = doc.effective_tab_width(&editor.config.options);
    let primary = view.cursors.primary_index();
    let spans = view.cursors.iter().enumerate().filter_map(|(i, cursor)| {
        let spans = selection_spans(&doc.text, cursor, kind, tab);
        let span = spans.first()?;
        let linewise = kind == VisualKind::Line;
        Some((
            OpRange {
                start: span.start,
                end: span.end,
                linewise,
            },
            i == primary,
        ))
    });
    spans.collect()
}

/// An operator that always acts on whole lines (`>`, `<`, `=`): the
/// lines from the first to the last span.
fn lines_operator(editor: &mut Editor, op: Operator) {
    let (_, spans) = take_selection(editor);
    if let (Some(first), Some(last)) = (spans.first(), spans.last()) {
        run_operator(
            editor,
            op,
            OpRange {
                start: first.start,
                end: last.end.max(first.start + 1),
                linewise: true,
            },
        );
    }
}

/// An operator on a block: one span per line, one changeset.
fn block_operator(editor: &mut Editor, op: Operator, spans: &[Span]) {
    let Some(top) = spans.first().map(|s| s.start) else {
        return;
    };
    if matches!(op, Operator::Yank | Operator::Delete | Operator::Change) {
        store_block(editor, op, spans);
    }
    let (view, doc) = editor.current_mut();
    if op == Operator::Change {
        doc.history.begin_step(&view.cursors);
    }
    match op {
        Operator::Delete | Operator::Change => edit_spans(editor, spans, |_| None),
        Operator::Lower | Operator::Upper | Operator::ToggleCase => {
            let (lower, upper) = (op == Operator::Lower, op == Operator::Upper);
            edit_spans(editor, spans, |old| Some(change_case(old, lower, upper)));
        }
        _ => {}
    }
    if op == Operator::Change {
        insert_at_columns(editor, &spans.iter().map(|s| s.start).collect::<Vec<_>>());
        let (view, doc) = editor.current_mut();
        doc.history.end_step(&view.cursors);
    } else {
        set_cursor(editor, top);
    }
}

/// Store the text of a block in the register: one line per span.
fn store_block(editor: &mut Editor, op: Operator, spans: &[Span]) {
    let text = &editor.current().1.text;
    let lines: Vec<String> = spans
        .iter()
        .map(|s| text.slice(s.start..s.end).to_string())
        .collect();
    let kind = if op == Operator::Yank {
        YankKind::Yank
    } else {
        YankKind::Delete
    };
    let yank = Yank {
        parts: Vec::new(),
        text: lines.join("\n"),
        linewise: false,
    };
    editor.registers.set(editor.register, yank, kind);
}

/// Replace the text of each span with `f(old)` (`None` deletes), as one
/// changeset.
fn edit_spans(editor: &mut Editor, spans: &[Span], f: impl Fn(&str) -> Option<String>) {
    let (view, doc) = editor.current_mut();
    let edits: Vec<Edit> = spans
        .iter()
        .map(|s| Edit {
            start: s.start,
            end: s.end,
            text: f(&doc.text.slice(s.start..s.end).to_string()),
        })
        .collect();
    doc.apply(
        ChangeSet::from_edits(doc.text.len_chars(), edits),
        &mut view.cursors,
    );
}

/// Put one cursor before (`I`) or after (`A`) the block on each line, and
/// start insert mode. `I` skips lines that end before the block. `A` uses
/// the end of a line that ends inside the block.
fn block_cursors(editor: &mut Editor, append: bool) {
    let (view, doc) = editor.current();
    let tab = doc.effective_tab_width(&editor.config.options);
    let cursor = *view.cursors.primary();
    let text = &doc.text;
    let anchor = cursor.anchor.unwrap_or(cursor.pos);
    let to_eol = cursor.want_col == Some(usize::MAX);
    let (left, right) = block_columns(text, anchor, cursor.pos, to_eol, tab);
    let (first, last) = (
        text.char_to_line(anchor.min(cursor.pos)),
        text.char_to_line(anchor.max(cursor.pos)),
    );
    let positions: Vec<usize> = (first..=last)
        .filter_map(|line| {
            let end = line_end_char(text, line);
            let start = text.line_to_char(line);
            if append {
                let col = if to_eol {
                    usize::MAX
                } else {
                    right.saturating_add(1)
                };
                Some((start + char_col_at_display(text, line, col, tab)).min(end))
            } else {
                let at = start + char_col_at_display(text, line, left, tab);
                (at < end || left == 0).then_some(at)
            }
        })
        .collect();
    exit(editor);
    insert_at_columns(editor, &positions);
}

/// Start insert mode with one cursor at each position. The first one is
/// primary. If a history step is already open (block `c`), the insert
/// joins it.
fn insert_at_columns(editor: &mut Editor, positions: &[usize]) {
    let Some(&first) = positions.first() else {
        return;
    };
    let mut cursors = Cursors::single(first);
    for &pos in &positions[1..] {
        cursors.push(Cursor::at(pos));
    }
    cursors.normalize();
    editor.current_mut().0.cursors = cursors;
    begin_insert(editor, 1, String::new());
    if let Some(session) = editor.insert.as_mut() {
        session.collapse_on_exit = true;
    }
}

fn set_cursor(editor: &mut Editor, pos: usize) {
    let (view, doc) = editor.current_mut();
    view.cursors = Cursors::single(clamp_normal(&doc.text, pos));
}

/// A text object in visual mode: select it at the primary cursor. A
/// linewise object (a paragraph) switches to linewise visual mode.
pub fn select_object(editor: &mut Editor, obj: TextObject, inner: bool, count: Option<usize>) {
    let (view, doc) = editor.current();
    let Some(r) = super::objects::select_object(
        doc,
        view.cursors.primary().pos,
        obj,
        inner,
        count.unwrap_or(1),
    ) else {
        return;
    };
    if r.start >= r.end {
        return;
    }
    let (view, _) = editor.current_mut();
    let cursor = view.cursors.primary_mut();
    cursor.anchor = Some(r.start);
    cursor.pos = r.end - 1;
    cursor.want_col = None;
    if r.linewise {
        editor.mode = Mode::Visual(VisualKind::Line);
    }
}

command!(visual_indent, "Indent the selected lines", |cx| {
    lines_operator(cx.editor, Operator::Indent);
});

command!(
    visual_dedent,
    "Remove one indent level from the selected lines",
    |cx| {
        lines_operator(cx.editor, Operator::Dedent);
    }
);

command!(visual_reindent, "Reindent the selected lines", |cx| {
    lines_operator(cx.editor, Operator::Reindent);
});

command!(
    visual_format,
    "Format or reflow the selected lines (gq)",
    |cx| {
        lines_operator(cx.editor, Operator::Format);
    }
);

command!(
    visual_cmdline,
    "Open the command line with the selected lines as the range ('<,'>)",
    |cx| {
        exit(cx.editor);
        super::cmdline::open(cx.editor, ':');
        cx.editor.cmdline.text = "'<,'>".to_string();
        cx.editor.cmdline.cursor = 5;
    }
);
