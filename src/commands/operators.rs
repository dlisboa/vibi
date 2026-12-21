//! Operators: `d`, `c` and `y` with a motion, or on whole lines (`dd`).
//!
//! An operator runs in two steps:
//!
//! 1. Compute the range: `motion_range` turns the cursor position and a
//!    `MotionResult` into an `OpRange`, with vi's rules for exclusive,
//!    inclusive and linewise motions.
//! 2. Act on the range: `run_operator` yanks, deletes or changes it.
//!
//! The vi special cases are in step 1: `cw` acts like `ce`, `dw` at the
//! end of a line does not join lines, and an exclusive motion that ends at
//! the start of a line stops at the end of the line before it.
//! `docs/vi-grammar.md` §3 has examples.
//!
//! Phase 1 operators act on the primary cursor. Phase 2C runs them at each
//! cursor in one changeset.

use ropey::Rope;

use super::Operator;
use crate::core::changeset::{ChangeSet, Edit};
use crate::core::chars::{CharClass, char_class};
use crate::core::cursor::Cursor;
use crate::core::indent::{IndentOp, indent_edit, indent_unit, reindent_edits};
use crate::core::motion::{Motion, MotionCtx, MotionKind, MotionResult, apply_motion};
use crate::core::position::{clamp_normal, last_line, line_end_char};
use crate::core::textobject::TextObject;
use crate::editor::Editor;
use crate::editor::language::indent_rules;
use crate::editor::mode::Mode;
use crate::editor::register::{Yank, YankKind};

/// The text that an operator acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpRange {
    /// The first char.
    pub start: usize,
    /// The char after the last char.
    pub end: usize,
    /// True if the range is whole lines.
    pub linewise: bool,
}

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
    let range = if op == Operator::Change && is_change_word(text, cursor.pos, motion) {
        change_word_range(text, cursor, motion, count, ctx)
    } else {
        apply_motion(text, cursor, motion, count, ctx)
            .and_then(|res| motion_range(text, cursor.pos, motion, &res))
    }?;
    let lines_only = matches!(
        op,
        Operator::Indent
            | Operator::Dedent
            | Operator::Reindent
            | Operator::Filter
            | Operator::Format
    );
    Some(if lines_only {
        OpRange {
            linewise: true,
            ..range
        }
    } else {
        range
    })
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
            (r.start < r.end || op == Operator::Change).then_some((
                OpRange {
                    start: r.start,
                    end: r.end,
                    linewise: r.linewise,
                },
                i == primary,
            ))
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
            let line = text
                .char_to_line(c.pos.min(text.len_chars()))
                .min(last_line(text));
            let last = line
                .saturating_add(count.unwrap_or(1) - 1)
                .min(last_line(text));
            (line_range(text, line, last), i == primary)
        })
        .collect();
    super::multi_ops::run_ranges(editor, op, ranges);
}

/// The range for a motion result. `None` if the range is empty.
pub fn motion_range(
    text: &Rope,
    from: usize,
    motion: Motion,
    res: &MotionResult,
) -> Option<OpRange> {
    let (start, end) = (from.min(res.pos), from.max(res.pos));
    match res.kind {
        MotionKind::Linewise => Some(line_range(
            text,
            text.char_to_line(start),
            text.char_to_line(end),
        )),
        MotionKind::Inclusive => Some(OpRange {
            start,
            end: (end + 1).min(text.len_chars()),
            linewise: false,
        }),
        MotionKind::Exclusive => {
            exclusive_range(text, start, end, matches!(motion, Motion::WordStart { .. }))
        }
    }
}

/// An exclusive range, with vi's rule for an end at the start of a line:
/// the end moves to the end of the line before it. For other motions than
/// `w`, the range also becomes linewise if the start is at or before the
/// first non-blank char of its line (`:h exclusive-linewise`).
///
/// For `w`, "the start of a line" includes the indent: `dw` on the last
/// word of a line never deletes into the next line.
fn exclusive_range(text: &Rope, start: usize, end: usize, word_motion: bool) -> Option<OpRange> {
    let (start_line, end_line) = (text.char_to_line(start), text.char_to_line(end));
    let line_start = text.line_to_char(end_line);
    let at_line_start = if word_motion {
        only_blanks(text, line_start, end)
    } else {
        end == line_start
    };
    if end_line > start_line && at_line_start {
        if !word_motion && only_blanks(text, text.line_to_char(start_line), start) {
            return Some(line_range(text, start_line, end_line - 1));
        }
        let end = line_end_char(text, end_line - 1);
        return (end > start).then_some(OpRange {
            start,
            end,
            linewise: false,
        });
    }
    (end > start).then_some(OpRange {
        start,
        end,
        linewise: false,
    })
}

/// True if all chars in `from..to` are spaces or tabs.
fn only_blanks(text: &Rope, from: usize, to: usize) -> bool {
    text.slice(from..to).chars().all(|c| c == ' ' || c == '\t')
}

/// Whole lines `first..=last`, including the line ending of `last`.
pub fn line_range(text: &Rope, first: usize, last: usize) -> OpRange {
    let start = text.line_to_char(first);
    let end = if last + 1 < text.len_lines() {
        text.line_to_char(last + 1)
    } else {
        text.len_chars()
    };
    OpRange {
        start,
        end,
        linewise: true,
    }
}

/// `cw` and `cW` on a non-blank char act like `ce` and `cE`.
fn is_change_word(text: &Rope, pos: usize, motion: Motion) -> bool {
    matches!(motion, Motion::WordStart { .. })
        && pos < text.len_chars()
        && !matches!(
            char_class(text.char(pos), false),
            CharClass::Space | CharClass::Eol
        )
}

/// The range of `cw`: to the end of the word. On the last char of a word,
/// `ce` would go to the next word, so the first step is the char itself.
fn change_word_range(
    text: &Rope,
    cursor: &Cursor,
    motion: Motion,
    count: Option<usize>,
    ctx: &MotionCtx<'_>,
) -> Option<OpRange> {
    let Motion::WordStart { big } = motion else {
        return None;
    };
    let pos = cursor.pos;
    let class = char_class(text.char(pos), big);
    let at_word_end = pos + 1 >= text.len_chars() || char_class(text.char(pos + 1), big) != class;
    let steps = count.unwrap_or(1) - usize::from(at_word_end);
    let end = if steps == 0 {
        pos
    } else {
        apply_motion(text, cursor, Motion::WordEnd { big }, Some(steps), ctx)?.pos
    };
    Some(OpRange {
        start: pos,
        end: end + 1,
        linewise: false,
    })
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
        Operator::Lower | Operator::Upper | Operator::ToggleCase => case_range(editor, op, range),
        Operator::Indent | Operator::Dedent => indent_range(editor, op, range),
        Operator::Reindent => reindent_range(editor, range),
        Operator::Filter => filter_prompt(editor, range),
        Operator::Surround => super::surround::add(editor, &[(range, true)]),
        Operator::Format => format_range(editor, range),
    }
}

pub use crate::core::case::change_case;

/// `gu`, `gU`, `g~`: change the case of the range. The cursor goes to the
/// start of the range.
fn case_range(editor: &mut Editor, op: Operator, range: OpRange) {
    let (view, doc) = editor.current_mut();
    let old = doc.text.slice(range.start..range.end).to_string();
    let new = change_case(&old, op == Operator::Lower, op == Operator::Upper);
    if new != old {
        doc.apply(
            ChangeSet::replace(doc.text.len_chars(), range.start..range.end, &new),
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

/// `=` without a language server: set the indent of the lines of `range` to
/// the indent of the line above the range.
pub fn reindent_lines(editor: &mut Editor, range: OpRange) {
    indent_range(editor, Operator::Reindent, range);
}

/// `>`, `<`, `=`: change the indent of the whole lines that `range`
/// touches, in one changeset. Empty lines stay empty. The cursor goes to
/// the first non-blank char of the first line.
fn indent_range(editor: &mut Editor, op: Operator, range: OpRange) {
    let doc = editor.current().1;
    let tab = editor.doc_indent_width(doc);
    let unit = indent_unit(editor.doc_expand_tab(doc), tab);
    let rules = indent_rules(doc.language());
    let op = match op {
        Operator::Indent => IndentOp::Indent,
        Operator::Dedent => IndentOp::Dedent,
        _ => IndentOp::Reindent,
    };
    let (view, doc) = editor.current_mut();
    let text = &doc.text;
    let first = text.char_to_line(range.start);
    let last = text
        .char_to_line(range.end.saturating_sub(1).max(range.start))
        .min(last_line(text));
    let lines: Vec<usize> = (first..=last).collect();
    let edits: Vec<Edit> = if op == IndentOp::Reindent {
        reindent_edits(text, &lines, &unit, tab, rules)
    } else {
        lines
            .iter()
            .filter_map(|&line| indent_edit(text, line, op, &unit, tab, ""))
            .collect()
    };
    if !edits.is_empty() {
        doc.apply(
            ChangeSet::from_edits(text.len_chars(), edits),
            &mut view.cursors,
        );
    }
    let pos = super::first_non_blank_at(&doc.text, doc.text.line_to_char(first));
    *view.cursors.primary_mut() = Cursor::at(pos);
}

/// `!{motion}`: open the command line with the lines as the range, as vi
/// does: `:.!` for one line, `:3,5!` for several.
fn filter_prompt(editor: &mut Editor, range: OpRange) {
    let text = &editor.current().1.text;
    let first = text.char_to_line(range.start);
    let last = text
        .char_to_line(range.end.saturating_sub(1).max(range.start))
        .min(last_line(text));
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
    doc.apply(ChangeSet::delete(len, start..range.end), &mut view.cursors);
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
        let indent = text
            .slice(range.start..range.end)
            .chars()
            .take_while(|&c| c == ' ' || c == '\t')
            .count();
        let content_end = if range.end > range.start && text.char(range.end - 1) == '\n' {
            range.end - 1
        } else {
            range.end
        };
        ((range.start + indent).min(content_end), content_end)
    } else {
        (range.start, range.end)
    };
    let len = text.len_chars();
    doc.apply(ChangeSet::delete(len, start..end), &mut view.cursors);
    *view.cursors.primary_mut() = Cursor::at(start);
    editor.mode = Mode::Insert;
}

/// `gq`: format the lines of `range` with the configured external formatter,
/// or ask the language server to format them. The app reflows the lines
/// (`reflow_range`) if the server cannot format a range; without a formatter
/// or server, reflow at once.
fn format_range(editor: &mut Editor, range: OpRange) {
    let spec = editor
        .current()
        .1
        .language()
        .and_then(|l| crate::commands::format::formatter_for(&editor.config.formatters, l))
        .cloned();
    if let Some(spec) = spec {
        if let Err(err) =
            crate::commands::format::format_range(editor, &spec, range.start, range.end)
        {
            editor.set_error(err);
        }
        return;
    }
    if !editor.has_lsp() {
        return reflow_range(editor, range, None);
    }
    let request = crate::editor::lsp_state::LspRequest::Format(Some((range.start, range.end)));
    editor.lsp_requests.push(request);
}

/// Reflow the whole lines that `range` touches, to `width`,
/// `Options::text_width`, or `DEFAULT_TEXT_WIDTH`.
pub fn reflow_range(editor: &mut Editor, range: OpRange, width: Option<usize>) {
    let text = &editor.current().1.text;
    let first = text.char_to_line(range.start);
    let last = text
        .char_to_line(range.end.saturating_sub(1).max(range.start))
        .min(last_line(text));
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
        markdown: doc.language() == Some("markdown"),
    };
    let start = doc.text.line_to_char(first);
    let end = line_end_char(&doc.text, last);
    let old = doc.text.slice(start..end).to_string();
    let new = crate::core::reflow::reflow_text(&old, cfg);
    if new != old {
        doc.apply(
            ChangeSet::replace(doc.text.len_chars(), start..end, &new),
            &mut view.cursors,
        );
    }
    let pos = super::first_non_blank_at(&doc.text, doc.text.line_to_char(first));
    *view.cursors.primary_mut() = Cursor::at(pos);
}
