//! Operators: `d`, `c` and `y` with a motion, or on whole lines (`dd`).
//!
//! An operator runs in two steps:
//!
//! 1. Compute the range of each cursor. The vi special cases are in this
//!    step (`core::op_range`).
//! 2. Act on the range: `run_operator` yanks, deletes or changes it.
//!
//! Phase 1 operators act on the primary cursor. Phase 2C runs them at each
//! cursor in one changeset.

use ropey::Rope;

use super::Operator;
use crate::core::case::{Case, change_case};
use crate::core::changeset::Edit;
use crate::core::cursor::Cursor;
use crate::core::indent::{IndentOp, indent_edit};
use crate::core::motion::{Motion, MotionCtx, apply_motion};
use crate::core::op_range::{OpRange, change_word_range, motion_range};
use crate::core::position::{clamp_normal, indent_end, last_line, line_end_char, visible_line};
use crate::core::textobject::TextObject;
use crate::editor::Editor;
use crate::editor::mode::Mode;
use crate::editor::register::{Yank, YankKind};

/// Run `op` with `motion` from each cursor. Return false if no cursor
/// gets a range (the motion failed or covers nothing): then nothing
/// changes.
pub fn operate(editor: &mut Editor, op: Operator, motion: Motion, count: Option<usize>) -> bool {
    if let Motion::FindChar(search) = motion {
        editor.last_find = Some(search);
    }
    let inputs = super::MotionInputs::of(editor);
    let ctx = inputs.ctx();
    let (view, doc) = editor.current();
    let primary = view.cursors.primary_index();
    let ranges: Vec<(OpRange, bool)> = view
        .cursors
        .iter()
        .enumerate()
        .filter_map(|(i, cursor)| {
            range_for(&doc.text, cursor, op, motion, count, &ctx).map(|r| (r, i == primary))
        })
        .collect();
    if ranges.is_empty() {
        if let Motion::Mark { .. } = motion {
            editor.set_error("E20: Mark not set");
        }
        editor.failed = true;
        return false;
    }
    super::multi_ops::run_ranges(editor, op, ranges);
    true
}

/// The range of `op` with `motion` from one cursor.
fn range_for(
    text: &Rope,
    cursor: &Cursor,
    op: Operator,
    motion: Motion,
    count: Option<usize>,
    ctx: &MotionCtx<'_>,
) -> Option<OpRange> {
    let range = match motion {
        Motion::WordStart { big } if op == Operator::Change && on_word(text, cursor.pos) => {
            change_word_range(text, cursor, big, count, ctx)?
        }
        _ => {
            let result = apply_motion(text, cursor, motion, count, ctx)?;
            motion_range(text, cursor.pos, motion, &result)?
        }
    };
    let whole_lines = matches!(
        op,
        Operator::Indent
            | Operator::Dedent
            | Operator::Reindent
            | Operator::Filter
            | Operator::Format
    );
    Some(OpRange {
        linewise: range.linewise || whole_lines,
        ..range
    })
}

/// True if the char at `pos` is not white space: there, `cw` acts like `ce`.
fn on_word(text: &Rope, pos: usize) -> bool {
    text.get_char(pos).is_some_and(|c| !c.is_whitespace())
}

/// Run `op` on the text object `obj` at each cursor (`diw`). Return false
/// if no cursor has such an object.
pub fn operate_object(
    editor: &mut Editor,
    op: Operator,
    obj: TextObject,
    inner: bool,
    count: Option<usize>,
) -> bool {
    let (view, doc) = editor.current();
    let primary = view.cursors.primary_index();
    let ranges: Vec<(OpRange, bool)> = view
        .cursors
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let r = super::objects::select_object(doc, c.pos, obj, inner, count.unwrap_or(1))?;
            (r.start < r.end || op == Operator::Change).then_some((r, i == primary))
        })
        .collect();
    if ranges.is_empty() {
        return false;
    }
    super::multi_ops::run_ranges(editor, op, ranges);
    true
}

/// Run `op` on `count` whole lines from the line of each cursor (`dd`,
/// `3yy`).
pub fn operate_lines(editor: &mut Editor, op: Operator, count: Option<usize>) {
    let (view, doc) = editor.current();
    let text = &doc.text;
    let primary = view.cursors.primary_index();
    let ranges: Vec<(OpRange, bool)> = view
        .cursors
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let line = visible_line(text, c.pos);
            let last = line
                .saturating_add(count.unwrap_or(1) - 1)
                .min(last_line(text));
            (OpRange::whole_lines(text, line, last), i == primary)
        })
        .collect();
    super::multi_ops::run_ranges(editor, op, ranges);
}

/// Yank, delete or change `range`.
pub fn run_operator(editor: &mut Editor, op: Operator, range: OpRange) {
    if matches!(op, Operator::Yank | Operator::Delete | Operator::Change) {
        let yank = yank_text(&editor.current().1.text, range);
        let kind = if op == Operator::Yank {
            YankKind::Yank
        } else {
            YankKind::Delete
        };
        editor.registers.set(editor.register, yank, kind);
    }
    match op {
        Operator::Yank => yank_range(editor, range),
        Operator::Delete => delete_range(editor, range),
        Operator::Change => change_range(editor, range),
        Operator::Lower => case_range(editor, Case::Lower, range),
        Operator::Upper => case_range(editor, Case::Upper, range),
        Operator::ToggleCase => case_range(editor, Case::Toggle, range),
        Operator::Indent | Operator::Dedent => indent_range(editor, op, range),
        Operator::Reindent => reindent_range(editor, range),
        Operator::Filter => filter_prompt(editor, range),
        Operator::Surround => super::surround::add(editor, &[(range, true)]),
        Operator::Format => format_range(editor, range),
    }
}

/// `gu`, `gU`, `g~`: change the case of the range. The cursor goes to the
/// start of the range.
fn case_range(editor: &mut Editor, case: Case, range: OpRange) {
    let (view, doc) = editor.current_mut();
    let old = doc.text.slice(range.start..range.end).to_string();
    let new = change_case(&old, case);
    if new != old {
        doc.apply_edits(
            [Edit::replace(range.start..range.end, new)],
            &mut view.cursors,
        );
    }
    *view.cursors.primary_mut() = Cursor::at(clamp_normal(&doc.text, range.start));
}

/// `=`: with a language server, ask it to format the lines. The app sets
/// the indent of the lines itself (`reindent_lines`) if the server cannot
/// format a range. Without a server, set the indent at once. The cursor goes
/// to the first non-blank char of the first line in both cases.
fn reindent_range(editor: &mut Editor, range: OpRange) {
    if !editor.has_lsp() {
        return reindent_lines(editor, range);
    }
    let (view, doc) = editor.current_mut();
    let first = doc.text.char_to_line(range.start);
    let pos = super::first_non_blank_at(&doc.text, doc.text.line_to_char(first));
    *view.cursors.primary_mut() = Cursor::at(pos);
    let request = crate::editor::lsp_state::LspRequest::Reindent((range.start, range.end));
    editor.lsp_requests.push(request);
}

/// `=` without a language server: indent the lines of `range` with the
/// rules of the language (`editor::indent`).
pub fn reindent_lines(editor: &mut Editor, range: OpRange) {
    indent_range(editor, Operator::Reindent, range);
}

/// `>`, `<`, `=`: change the indent of the whole lines that `range`
/// touches, in one changeset. Empty lines stay empty. The cursor goes to
/// the first non-blank char of the first line.
fn indent_range(editor: &mut Editor, op: Operator, range: OpRange) {
    let text = &editor.current().1.text;
    let first = text.char_to_line(range.start);
    let lines: Vec<usize> = range.lines(text).collect();
    let edits = match indent_edits(editor, &lines, op) {
        Ok(edits) => edits,
        Err(message) => return editor.set_info(message),
    };
    let (view, doc) = editor.current_mut();
    if !edits.is_empty() {
        doc.apply_edits(edits, &mut view.cursors);
    }
    let pos = super::first_non_blank_at(&doc.text, doc.text.line_to_char(first));
    *view.cursors.primary_mut() = Cursor::at(pos);
}

/// The edits of `>`, `<` or `=` on `lines`, or the message that says why
/// `=` cannot indent them. Each line indents by the rules of its own
/// language.
pub(super) fn indent_edits(
    editor: &Editor,
    lines: &[usize],
    op: Operator,
) -> Result<Vec<Edit>, String> {
    let doc = editor.current().1;
    let op = match op {
        Operator::Indent => IndentOp::Indent,
        Operator::Dedent => IndentOp::Dedent,
        _ => return crate::editor::indent::reindent(editor, lines),
    };
    let shift = |&line: &usize| indent_edit(&doc.text, line, op, &editor.line_indent(doc, line));
    Ok(lines.iter().filter_map(shift).collect())
}

/// `!{motion}`: open the command line with the lines as the range, as vi
/// does: `:.!` for one line, `:3,5!` for several.
fn filter_prompt(editor: &mut Editor, range: OpRange) {
    let (first, last) = range.lines(&editor.current().1.text).into_inner();
    let prefix = if first == last {
        ".!".to_string()
    } else {
        format!("{},{}!", first + 1, last + 1)
    };
    super::cmdline::open(editor, ':');
    editor.cmdline.cursor = prefix.chars().count();
    editor.cmdline.text = prefix;
}

/// The text of `range` as a yank. A linewise yank always ends with `\n`.
pub fn yank_text(text: &Rope, range: OpRange) -> Yank {
    let mut s = text.slice(range.start..range.end).to_string();
    if range.linewise && !s.ends_with('\n') {
        s.push('\n');
    }
    Yank {
        parts: Vec::new(),
        text: s,
        linewise: range.linewise,
    }
}

/// `y`: the cursor moves to the start of the range, unless the range is
/// whole lines that start on the cursor line.
fn yank_range(editor: &mut Editor, range: OpRange) {
    let (view, doc) = editor.current_mut();
    let cursor = view.cursors.primary_mut();
    let same_line = doc.text.char_to_line(cursor.pos.min(doc.text.len_chars()))
        == doc.text.char_to_line(range.start);
    if !(range.linewise && same_line) {
        cursor.pos = range.start;
        cursor.want_col = None;
    }
}

/// `d`: delete the range. A linewise delete of the last line also deletes
/// the line break before it, so no empty line stays at the end.
fn delete_range(editor: &mut Editor, range: OpRange) {
    let (view, doc) = editor.current_mut();
    let len = doc.text.len_chars();
    let mut start = range.start;
    if range.linewise && range.end == len && start > 0 && doc.text.char(len - 1) != '\n' {
        start -= 1;
    }
    doc.apply_edits([Edit::delete(start..range.end)], &mut view.cursors);
    let text = &doc.text;
    let pos = if range.linewise {
        super::first_non_blank_at(text, start)
    } else {
        clamp_normal(text, range.start)
    };
    *view.cursors.primary_mut() = Cursor::at(pos);
}

/// `c`: delete the range and start insert mode, in one undo step. A
/// linewise change keeps the indent of the first line and one line break.
fn change_range(editor: &mut Editor, range: OpRange) {
    let (view, doc) = editor.current_mut();
    doc.history.begin_session(&view.cursors);
    let text = &doc.text;
    let (start, end) = if range.linewise {
        let content_start = indent_end(text, text.char_to_line(range.start));
        let content_end = if range.end > range.start && text.char(range.end - 1) == '\n' {
            range.end - 1
        } else {
            range.end
        };
        (content_start.min(content_end), content_end)
    } else {
        (range.start, range.end)
    };
    doc.apply_edits([Edit::delete(start..end)], &mut view.cursors);
    *view.cursors.primary_mut() = Cursor::at(start);
    editor.mode = Mode::Insert;
}

/// `gq`: with a language server, ask it to format the lines of `range`. The
/// app reflows the lines (`reflow_range`) if the server cannot format a range.
/// Without a server, reflow at once.
fn format_range(editor: &mut Editor, range: OpRange) {
    if !editor.has_lsp() {
        return reflow_range(editor, range, None);
    }
    let request = crate::editor::lsp_state::LspRequest::Format(Some((range.start, range.end)));
    editor.lsp_requests.push(request);
}

/// Reflow the whole lines that `range` touches, to `width`,
/// `Options::text_width`, or `DEFAULT_TEXT_WIDTH`.
pub fn reflow_range(editor: &mut Editor, range: OpRange, width: Option<usize>) {
    let (first, last) = range.lines(&editor.current().1.text).into_inner();
    reflow_lines(editor, first, last, width);
}

/// Reflow lines `first..=last` as one undo step. Move the cursor to the first
/// non-blank char of `first`.
pub fn reflow_lines(editor: &mut Editor, first: usize, last: usize, width: Option<usize>) {
    let opts = &editor.config.options;
    let max_width = width
        .or(opts.text_width)
        .unwrap_or(crate::core::reflow::DEFAULT_TEXT_WIDTH);
    let tab_width = opts.tab_width;
    let (view, doc) = editor.current_mut();
    let cfg = crate::core::reflow::ReflowConfig {
        width: max_width,
        tab_width,
        markdown: doc.line_language(first) == Some("markdown"),
    };
    let start = doc.text.line_to_char(first);
    let end = line_end_char(&doc.text, last);
    let old = doc.text.slice(start..end).to_string();
    let new = crate::core::reflow::reflow_text(&old, cfg);
    if new != old {
        doc.apply_edits([Edit::replace(start..end, new)], &mut view.cursors);
    }
    let pos = super::first_non_blank_at(&doc.text, doc.text.line_to_char(first));
    *view.cursors.primary_mut() = Cursor::at(pos);
}
