//! Operators: `d`, `c` and `y` with a motion, or on whole lines (`dd`).
//!
//! An operator runs in two steps:
//!
//! 1. Compute the range of each cursor. The vi special cases are in this
//!    step (`core::op_range`).
//! 2. Act on the ranges: `run_operator` yanks, deletes or changes them.
//!
//! All the edits of an operator are **one** changeset, so one `u` undoes
//! the change at every cursor. One cursor is a list of one range. It
//! differs from several cursors in these points:
//!
//! - The yank of several cursors has one part per range (`Yank::parts`), so
//!   that `p` with the same number of cursors pastes each its own part.
//! - With several ranges, the cursors that have no range go away.
//! - `=` asks the language server only for one range.
//!
//! An operator that changes no text makes no undo step
//! (`Document::apply_edits`). Vim makes one.
//!
//! `!` and `gq` act on the range of the primary cursor only.

use ropey::Rope;

use super::Operator;
use crate::core::case::{Case, change_case};
use crate::core::changeset::{Assoc, ChangeSet, Edit};
use crate::core::cursor::{Cursor, Cursors};
use crate::core::grapheme::next_grapheme;
use crate::core::indent::{IndentOp, indent_edit};
use crate::core::motion::{Motion, MotionCtx, apply_motion};
use crate::core::op_range::{OpRange, OpRanges, change_word_range, motion_range};
use crate::core::position::{clamp_normal, indent_end, last_line, line_end_char, visible_line};
use crate::core::textobject::TextObject;
use crate::editor::Editor;
use crate::editor::lsp_state::LspRequest;
use crate::editor::mode::Mode;
use crate::editor::register::Yank;
use crate::editor::view::View;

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
    let ranges = OpRanges::of_cursors(&view.cursors, |cursor| {
        range_for(&doc.text, cursor, op, motion, count, &ctx)
    });
    if ranges.list.is_empty() {
        if let Motion::Mark { .. } = motion {
            editor.set_error("E20: Mark not set");
        }
        editor.failed = true;
        return false;
    }
    run_operator(editor, op, ranges);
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
        _ => match apply_motion(text, cursor, motion, count, ctx) {
            Some(result) => motion_range(text, cursor.pos, motion, &result)?,
            None => last_char_range(text, cursor.pos, motion)?,
        },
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

/// The range of `e` or `E` that cannot move because no word follows: the
/// char at `pos`, as vi does for `de`. `None` for another motion, or with
/// no char at `pos`.
fn last_char_range(text: &Rope, pos: usize, motion: Motion) -> Option<OpRange> {
    let word_end = matches!(motion, Motion::WordEnd { .. });
    let on_char = text.get_char(pos).is_some_and(|c| c != '\n');
    if !word_end || !on_char {
        return None;
    }
    let end = next_grapheme(text, pos);
    let at_end = text.slice(end..).chars().all(char::is_whitespace);
    at_end.then(|| OpRange::chars(pos, end))
}

/// True if the char at `pos` is not white space: there, `cw` acts like `ce`.
fn on_word(text: &Rope, pos: usize) -> bool {
    text.get_char(pos).is_some_and(|c| !c.is_whitespace())
}

/// Run `op` on the text object `obj` at each cursor (`diw`). Do nothing if
/// no cursor has such an object.
pub fn operate_object(
    editor: &mut Editor,
    op: Operator,
    obj: TextObject,
    inner: bool,
    count: Option<usize>,
) {
    let (view, doc) = editor.current();
    let ranges = OpRanges::of_cursors(&view.cursors, |cursor| {
        let count = count.unwrap_or(1);
        super::objects::select_object(doc, cursor.pos, obj, inner, count)
            .filter(|range| range.start < range.end || op == Operator::Change)
    });
    if !ranges.list.is_empty() {
        run_operator(editor, op, ranges);
    }
}

/// Run `op` on `count` whole lines from the line of each cursor (`dd`,
/// `3yy`). A count of 2 or more fails on the last line, as in vi.
pub fn operate_lines(editor: &mut Editor, op: Operator, count: Option<usize>) {
    let (view, doc) = editor.current();
    let text = &doc.text;
    let count = count.unwrap_or(1);
    let ranges = OpRanges::of_cursors(&view.cursors, |cursor| {
        let line = visible_line(text, cursor.pos);
        if count > 1 && line == last_line(text) {
            return None;
        }
        let last = line.saturating_add(count - 1).min(last_line(text));
        Some(OpRange::whole_lines(text, line, last))
    });
    if ranges.list.is_empty() {
        editor.failed = true;
        return;
    }
    run_operator(editor, op, ranges);
}

/// Run `op` on `ranges`, without the ranges that overlap the one before.
pub fn run_operator(editor: &mut Editor, op: Operator, ranges: OpRanges) {
    let ranges = &ranges.without_overlaps();
    if let Some(kind) = op.yank_kind() {
        let yank = yank_ranges(&editor.current().1.text, &ranges.list);
        editor.registers.set(editor.register, yank, kind);
    }
    match op {
        Operator::Yank => go_to_starts(editor, ranges),
        Operator::Delete => delete(editor, ranges),
        Operator::Change => change(editor, ranges),
        Operator::Lower => set_case(editor, Case::Lower, ranges),
        Operator::Upper => set_case(editor, Case::Upper, ranges),
        Operator::ToggleCase => set_case(editor, Case::Toggle, ranges),
        Operator::Indent | Operator::Dedent => indent(editor, op, ranges),
        Operator::Reindent => reindent(editor, ranges),
        Operator::Filter => filter_prompt(editor, ranges.list[ranges.primary]),
        Operator::Format => format_range(editor, ranges.list[ranges.primary]),
        Operator::Surround => super::surround::add(editor, ranges),
    }
}

/// The text of `ranges` as a yank: one part per range if there are several.
pub(super) fn yank_ranges(text: &Rope, ranges: &[OpRange]) -> Yank {
    if let [range] = ranges {
        return yank_text(text, *range);
    }
    let parts: Vec<String> = ranges.iter().map(|r| yank_text(text, *r).text).collect();
    let linewise = ranges.iter().all(|r| r.linewise);
    Yank {
        text: parts.join(if linewise { "" } else { "\n" }),
        linewise,
        parts,
    }
}

/// The text of `range` as a yank. A linewise yank always ends with `\n`.
pub fn yank_text(text: &Rope, range: OpRange) -> Yank {
    let mut s = text.slice(range.start..range.end).to_string();
    if range.linewise && !s.ends_with('\n') {
        s.push('\n');
    }
    Yank::new(s, range.linewise)
}

/// Put the cursor of each range at its position in `positions`. With one
/// range, only the primary cursor moves: a cursor without a range stays.
pub(super) fn place_cursors(view: &mut View, positions: &[usize], primary: usize) {
    if let [pos] = positions {
        *view.cursors.primary_mut() = Cursor::at(*pos);
    } else {
        view.cursors = Cursors::from_positions(positions, primary);
    }
}

/// `y`: the cursors go to the start of their ranges. One cursor stays if its
/// range is whole lines that start on the cursor line.
fn go_to_starts(editor: &mut Editor, ranges: &OpRanges) {
    let (view, doc) = editor.current_mut();
    let text = &doc.text;
    if let [range] = ranges.list.as_slice() {
        let cursor = view.cursors.primary_mut();
        let cursor_line = text.char_to_line(cursor.pos.min(text.len_chars()));
        if !(range.linewise && cursor_line == text.char_to_line(range.start)) {
            *cursor = Cursor::at(range.start);
        }
        return;
    }
    view.cursors = Cursors::from_positions(&clamped_starts(text, ranges), ranges.primary);
}

/// The start of each range, clamped for normal mode.
fn clamped_starts(text: &Rope, ranges: &OpRanges) -> Vec<usize> {
    let starts = ranges.list.iter().map(|r| clamp_normal(text, r.start));
    starts.collect()
}

/// `d`: delete the ranges.
fn delete(editor: &mut Editor, ranges: &OpRanges) {
    let (view, doc) = editor.current_mut();
    let edits = delete_edits(&doc.text, &ranges.list);
    let cs = ChangeSet::from_edits(doc.text.len_chars(), edits);
    // Not the starts of the edits: one edit can delete several ranges.
    let starts = ranges.starts();
    let starts: Vec<usize> = starts
        .iter()
        .map(|&s| cs.map_pos(s, Assoc::Before))
        .collect();
    doc.apply(cs, &mut view.cursors);
    let cursor_of = |(range, &start): (&OpRange, &usize)| {
        if range.linewise {
            super::first_non_blank_at(&doc.text, start)
        } else {
            clamp_normal(&doc.text, start)
        }
    };
    let positions: Vec<usize> = ranges.list.iter().zip(&starts).map(cursor_of).collect();
    place_cursors(view, &positions, ranges.primary);
}

/// The edits of `d`. Whole lines that touch are one edit: the line break
/// that `delete_edit` adds before the last line can be in the range before.
fn delete_edits(text: &Rope, ranges: &[OpRange]) -> Vec<Edit> {
    ranges
        .chunk_by(|a, b| a.linewise && b.linewise && a.end == b.start)
        .map(|run| {
            let end = run[run.len() - 1].end;
            delete_edit(text, OpRange { end, ..run[0] })
        })
        .collect()
}

/// The edit of `d`. A linewise delete of the last line also deletes the
/// line break before it, so no empty line stays at the end.
fn delete_edit(text: &Rope, range: OpRange) -> Edit {
    let at_end = range.linewise && range.end == text.len_chars() && range.start > 0;
    if at_end && text.char(range.end - 1) != '\n' {
        return Edit::delete(range.start - 1..range.end);
    }
    Edit::delete(range.start..range.end)
}

/// `c`: delete the ranges and start insert mode, in one undo step.
fn change(editor: &mut Editor, ranges: &OpRanges) {
    let (view, doc) = editor.current_mut();
    doc.history.begin_session(&view.cursors);
    let edits = ranges.list.iter().map(|r| change_edit(&doc.text, *r));
    let edits: Vec<Edit> = edits.collect();
    let positions = doc.apply_edits(edits, &mut view.cursors);
    place_cursors(view, &positions, ranges.primary);
    editor.mode = Mode::Insert;
}

/// The edit of `c`. A linewise change keeps the indent of the first line
/// and one line break.
fn change_edit(text: &Rope, range: OpRange) -> Edit {
    if !range.linewise {
        return Edit::delete(range.start..range.end);
    }
    let start = indent_end(text, text.char_to_line(range.start));
    let end = if range.end > range.start && text.char(range.end - 1) == '\n' {
        range.end - 1
    } else {
        range.end
    };
    Edit::delete(start.min(end)..end)
}

/// `gu`, `gU`, `g~`: change the case of the ranges. The cursors go to the
/// start of their ranges.
fn set_case(editor: &mut Editor, case: Case, ranges: &OpRanges) {
    let (view, doc) = editor.current_mut();
    let edit_of = |range: &OpRange| {
        let old = doc.text.slice(range.start..range.end).to_string();
        Edit::replace(range.start..range.end, change_case(&old, case))
    };
    let edits: Vec<Edit> = ranges.list.iter().map(edit_of).collect();
    doc.apply_edits(edits, &mut view.cursors);
    let positions = clamped_starts(&doc.text, ranges);
    place_cursors(view, &positions, ranges.primary);
}

/// `=`: with a language server, ask it to format the lines. The app sets
/// the indent of the lines itself (`reindent_lines`) if the server cannot
/// format a range. Without a server, set the indent at once. The cursor goes
/// to the first non-blank char of the first line in both cases.
fn reindent(editor: &mut Editor, ranges: &OpRanges) {
    if let [range] = ranges.list.as_slice()
        && editor.has_lsp()
    {
        let (view, doc) = editor.current_mut();
        let pos = super::first_non_blank_at(&doc.text, range.start);
        *view.cursors.primary_mut() = Cursor::at(pos);
        let request = LspRequest::Reindent((range.start, range.end));
        editor.lsp_requests.push(request);
    } else {
        indent(editor, Operator::Reindent, ranges);
    }
}

/// `=` without a language server: indent the lines of `range` with the
/// rules of the language (`editor::indent`).
pub fn reindent_lines(editor: &mut Editor, range: OpRange) {
    indent(editor, Operator::Reindent, &OpRanges::single(range));
}

/// `>`, `<`, `=`: change the indent of the whole lines that the ranges
/// touch. Empty lines stay empty. Each cursor goes to the first non-blank
/// char of the first line of its range.
fn indent(editor: &mut Editor, op: Operator, ranges: &OpRanges) {
    let text = &editor.current().1.text;
    let mut lines: Vec<usize> = ranges.list.iter().flat_map(|r| r.lines(text)).collect();
    lines.dedup();
    let edits = match indent_edits(editor, &lines, op) {
        Ok(edits) => edits,
        Err(message) => return editor.set_info(message),
    };
    let first_line = |range: &OpRange| text.char_to_line(range.start);
    let first_lines: Vec<usize> = ranges.list.iter().map(first_line).collect();
    let (view, doc) = editor.current_mut();
    doc.apply_edits(edits, &mut view.cursors);
    let text = &doc.text;
    let cursor_on = |&line: &usize| super::first_non_blank_at(text, text.line_to_char(line));
    let positions: Vec<usize> = first_lines.iter().map(cursor_on).collect();
    place_cursors(view, &positions, ranges.primary);
}

/// The edits of `>`, `<` or `=` on `lines`, or the message that says why
/// `=` cannot indent them. Each line indents by the rules of its own
/// language.
fn indent_edits(editor: &Editor, lines: &[usize], op: Operator) -> Result<Vec<Edit>, String> {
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
    super::cmdline::open_with(editor, ':', prefix);
}

/// `gq`: with a language server, ask it to format the lines of `range`. The
/// app reflows the lines (`reflow_range`) if the server cannot format a range.
/// Without a server, reflow at once.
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
        return reflow_range(editor, range);
    }
    let request = LspRequest::Format(Some((range.start, range.end)));
    editor.lsp_requests.push(request);
}

/// Reflow the whole lines that `range` touches.
pub fn reflow_range(editor: &mut Editor, range: OpRange) {
    let (first, last) = range.lines(&editor.current().1.text).into_inner();
    reflow_lines(editor, first, last, None);
}

/// Reflow lines `first..=last` as one undo step, to `width`,
/// `Options::text_width`, or `DEFAULT_TEXT_WIDTH`. Move the cursor to the
/// first non-blank char of `first`.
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
    doc.apply_edits([Edit::replace(start..end, new)], &mut view.cursors);
    super::cursor_to_line(view, &doc.text, first);
}
