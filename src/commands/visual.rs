//! The visual modes: `v`, `V`, `<C-v>`, and the operators on a selection.
//!
//! Entering a visual mode sets `Cursor::anchor` to the cursor position.
//! Motions then move the head (`Cursor::pos`). An operator key acts at
//! once on `core::selection::selection_spans`, then visual mode ends.
//!
//! Char and line selections reuse `operators::run_operator`, so `d`, `y`,
//! `c` follow the same rules as with a motion. A block selection has one
//! span per line; its edits are one changeset (`edit_spans`). Block `c`,
//! `I` and `A` put one cursor on each line and start insert mode: the
//! typed text appears on all lines at once. For `c` and `I`, these are the
//! lines of `core::selection::block_rows`.

use ropey::Rope;

use super::Operator;
use super::edit::join;
use super::insert::begin_insert;
use super::operators::run_operator;
use crate::command;
use crate::core::case::{Case, change_case};
use crate::core::changeset::Edit;
use crate::core::cursor::{Cursor, Cursors};
use crate::core::op_range::{OpRange, OpRanges};
use crate::core::position::{clamp_normal, line_end_char};
use crate::core::selection::{Span, VisualKind, block_columns, block_rows, selection_spans};
use crate::core::textobject::TextObject;
use crate::core::width::char_col_at_display;
use crate::editor::Editor;
use crate::editor::last_visual::LastVisual;
use crate::editor::mode::Mode;
use crate::editor::register::Yank;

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
        let (view, doc) = cx.editor.current_mut();
        if let Some(last) = &doc.last_visual
            && let Some(cursor) = last.cursor(&doc.text)
        {
            view.cursors = Cursors::single(0);
            *view.cursors.primary_mut() = cursor;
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
            replace_chars(cx.editor, c);
        }
    }
);

command!(visual_join, "Join the selected lines", |cx| {
    if let Some(range) = take_lines(cx.editor) {
        let text = &cx.editor.current().1.text;
        let lines = range.lines(text);
        set_cursor(cx.editor, text.line_to_char(*lines.start()));
        join(cx.editor, lines.count(), false);
    }
});

command!(
    block_insert,
    "Insert before the block on each line (I)",
    |cx| {
        let starts: Vec<usize> = selected_rows(cx.editor).iter().map(|r| r.start).collect();
        exit(cx.editor);
        insert_at_columns(cx.editor, &starts);
    }
);

command!(
    block_append,
    "Append after the block on each line (A)",
    |cx| {
        let ends = block_ends(cx.editor);
        exit(cx.editor);
        insert_at_columns(cx.editor, &ends);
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
/// `>` to its start and end, and clear the anchors. The head of a selection
/// can be on a line break (`v$`), but a cursor in normal mode cannot.
pub fn exit(editor: &mut Editor) {
    if let Mode::Visual(kind) = editor.mode {
        let (view, doc) = editor.current_mut();
        let cursor = view.cursors.primary();
        doc.last_visual = Some(LastVisual::new(kind, cursor, &doc.text));
        let anchor = cursor.anchor.unwrap_or(cursor.pos);
        doc.marks.set('<', anchor.min(cursor.pos));
        doc.marks.set('>', anchor.max(cursor.pos));
    }
    let (view, doc) = editor.current_mut();
    for cursor in view.cursors.iter_mut() {
        cursor.anchor = None;
    }
    view.cursors.clamp_normal(&doc.text);
    view.cursors.normalize();
    editor.mode = Mode::Normal;
}

/// The kind of the selection. Outside the visual modes, `Char`.
fn visual_kind(editor: &Editor) -> VisualKind {
    match editor.mode {
        Mode::Visual(kind) => kind,
        _ => VisualKind::Char,
    }
}

/// The selection of the primary cursor, then leave visual mode.
fn take_selection(editor: &mut Editor) -> (VisualKind, Vec<Span>) {
    let kind = visual_kind(editor);
    let (view, doc) = editor.current();
    let tab = editor.doc_tab_width(doc);
    let spans = selection_spans(&doc.text, view.cursors.primary(), kind, tab);
    exit(editor);
    (kind, spans)
}

/// The part of each line that is in the block of the primary cursor
/// (`block_rows`).
pub(super) fn selected_rows(editor: &Editor) -> Vec<Span> {
    let (view, doc) = editor.current();
    block_rows(&doc.text, view.cursors.primary(), editor.doc_tab_width(doc))
}

/// The lines from the first to the last span of the primary selection, as
/// one range. Then leave visual mode.
fn take_lines(editor: &mut Editor) -> Option<OpRange> {
    let (_, spans) = take_selection(editor);
    let start = spans.first()?.start;
    Some(OpRange {
        start,
        end: spans.last()?.end.max(start + 1),
        linewise: true,
    })
}

/// The range of an operator for one span of a selection.
fn span_range(span: Span, kind: VisualKind) -> OpRange {
    OpRange {
        start: span.start,
        end: span.end,
        linewise: kind == VisualKind::Line,
    }
}

/// Run an operator on the selection. A char or line selection gives one
/// range for each cursor.
fn operator(editor: &mut Editor, op: Operator) {
    if editor.mode == Mode::Visual(VisualKind::Block) {
        let rows = selected_rows(editor);
        exit(editor);
        return block_operator(editor, op, &rows);
    }
    let ranges = selection_ranges(editor);
    exit(editor);
    run_operator(editor, op, ranges);
}

/// The ranges of each cursor's selection: one, or one per line for a block.
pub(super) fn selection_ranges(editor: &Editor) -> OpRanges {
    let kind = visual_kind(editor);
    let (view, doc) = editor.current();
    let tab = editor.doc_tab_width(doc);
    OpRanges::of_cursors(&view.cursors, |cursor| {
        let spans = selection_spans(&doc.text, cursor, kind, tab);
        spans.into_iter().map(|span| span_range(span, kind))
    })
}

/// An operator that always acts on whole lines (`>`, `<`, `=`, `gq`).
fn lines_operator(editor: &mut Editor, op: Operator) {
    if let Some(range) = take_lines(editor) {
        run_operator(editor, op, OpRanges::single(range));
    }
}

/// An operator on the `rows` of a block, as one changeset. Only `c` uses the
/// rows that have no text.
fn block_operator(editor: &mut Editor, op: Operator, rows: &[Span]) {
    if let Some(kind) = op.yank_kind()
        && let Some(yank) = block_yank(&editor.current().1.text, rows)
    {
        editor.registers.set(editor.register, yank, kind);
    }
    if op == Operator::Change {
        return change_block(editor, rows);
    }
    let Some(top) = rows.first().map(|row| row.start) else {
        return;
    };
    let spans: Vec<Span> = rows.iter().copied().filter(|r| !r.is_empty()).collect();
    if spans.is_empty() {
        return;
    }
    let mut case = |case| {
        edit_spans(editor, &spans, |old| Some(change_case(old, case)));
    };
    match op {
        Operator::Lower => case(Case::Lower),
        Operator::Upper => case(Case::Upper),
        Operator::ToggleCase => case(Case::Toggle),
        Operator::Delete => {
            edit_spans(editor, &spans, |_| None);
        }
        _ => {}
    }
    set_cursor(editor, top);
}

/// Block `c`: delete the block and start insert mode on each of its rows, in
/// one undo step.
fn change_block(editor: &mut Editor, rows: &[Span]) {
    let (view, doc) = editor.current_mut();
    doc.history.begin_step(&view.cursors);
    let starts = edit_spans(editor, rows, |_| None);
    insert_at_columns(editor, &starts);
    let (view, doc) = editor.current_mut();
    doc.history.end_step(&view.cursors);
}

/// The text of the block `rows` as a yank: one line per row that has text.
/// `None` if no row has text.
pub(super) fn block_yank(text: &Rope, rows: &[Span]) -> Option<Yank> {
    let lines: Vec<String> = rows
        .iter()
        .filter(|row| !row.is_empty())
        .map(|row| text.slice(row.start..row.end).to_string())
        .collect();
    (!lines.is_empty()).then(|| Yank::new(lines.join("\n"), false))
}

/// Replace the text of each span with `f(old)` (`None` deletes), as one
/// changeset. Return where each span starts after the change: an edit moves
/// the lines below it.
fn edit_spans(
    editor: &mut Editor,
    spans: &[Span],
    f: impl Fn(&str) -> Option<String>,
) -> Vec<usize> {
    let (view, doc) = editor.current_mut();
    let edits: Vec<Edit> = spans
        .iter()
        .map(|s| Edit {
            start: s.start,
            end: s.end,
            text: f(&doc.text.slice(s.start..s.end).to_string()),
        })
        .collect();
    doc.apply_edits(edits, &mut view.cursors)
}

/// Visual `r`: put `c` in the place of each char of the selections, but not
/// of the line breaks. Each cursor goes to the start of its selection. A
/// block has one cursor, which goes to the first line.
fn replace_chars(editor: &mut Editor, c: char) {
    let block = editor.mode == Mode::Visual(VisualKind::Block);
    let (spans, primary) = if block {
        (take_selection(editor).1, 0)
    } else {
        let ranges = selection_ranges(editor).without_overlaps();
        exit(editor);
        let spans = ranges.list.iter().map(|r| Span {
            start: r.start,
            end: r.end,
        });
        (spans.collect(), ranges.primary)
    };
    let mut starts = edit_spans(editor, &spans, |old| {
        Some(old.chars().map(|o| if o == '\n' { o } else { c }).collect())
    });
    if block {
        starts.truncate(1);
    }
    let (view, doc) = editor.current_mut();
    let positions: Vec<usize> = starts.iter().map(|&s| clamp_normal(&doc.text, s)).collect();
    if !positions.is_empty() {
        view.cursors = Cursors::from_positions(&positions, primary);
    }
}

/// Where block `A` inserts on each line: after the block, or at the end of a
/// line that ends before that.
fn block_ends(editor: &Editor) -> Vec<usize> {
    let (view, doc) = editor.current();
    let tab = editor.doc_tab_width(doc);
    let cursor = view.cursors.primary();
    let text = &doc.text;
    let anchor = cursor.anchor.unwrap_or(cursor.pos);
    let to_eol = cursor.want_col == Some(usize::MAX);
    let (_, right) = block_columns(text, anchor, cursor.pos, to_eol, tab);
    let (first, last) = (
        text.char_to_line(anchor.min(cursor.pos)),
        text.char_to_line(anchor.max(cursor.pos)),
    );
    (first..=last)
        .map(|line| {
            let after = char_col_at_display(text, line, right.saturating_add(1), tab);
            (text.line_to_char(line) + after).min(line_end_char(text, line))
        })
        .collect()
}

/// Start insert mode with one cursor at each position. The first one is
/// primary. If a history step is already open (block `c`), the insert
/// joins it.
fn insert_at_columns(editor: &mut Editor, positions: &[usize]) {
    if positions.is_empty() {
        return;
    }
    editor.current_mut().0.cursors = Cursors::from_positions(positions, 0);
    begin_insert(editor, 1, String::new());
    if let Some(session) = editor.insert.as_mut() {
        session.collapse_on_exit = true;
    }
}

/// One cursor at `pos`, clamped for normal mode.
pub(super) fn set_cursor(editor: &mut Editor, pos: usize) {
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
    *editor.current_mut().0.cursors.primary_mut() = Cursor::selecting(r.start, r.end);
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
        super::cmdline::open_with(cx.editor, ':', "'<,'>".to_string());
    }
);
