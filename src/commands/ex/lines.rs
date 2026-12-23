//! Ex commands on lines: `:d :y :m :t :j :> :< :normal :g :v`.
//!
//! Each command acts on `ExArgs::lines` (the cursor line without a range).
//! `:normal` and `:g` need the app (to send keys, or to run more ex
//! commands), so they push an `ExRequest` and the app runs it after this
//! command returns.

#![expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]

use super::range::{LineRange, RangeCtx, address};
use super::{ExArgs, ExCommand, substitute};
use crate::commands::operators::{run_operator, yank_text};
use crate::commands::{Operator, cursor_line};
use crate::core::changeset::Edit;
use crate::core::cursor::Cursor;
use crate::core::op_range::{OpRange, OpRanges};
use crate::core::position::{last_line, line_end_char, line_text};
use crate::core::search::{Pattern, matches_in_line};
use crate::editor::register::YankKind;
use crate::editor::{Editor, ExRequest, SearchState};

/// The commands of this module, in match order.
pub static COMMANDS: &[ExCommand] = &[
    ExCommand::new("delete", "d", del)
        .with_doc("Delete lines [into register x]: :[range]d [x]")
        .with_aliases(&["delete-lines"])
        .with_args(),
    ExCommand::new("yank", "y", yank)
        .with_doc("Yank lines [into register x]: :[range]y [x]")
        .with_aliases(&["yank-lines"])
        .with_args(),
    ExCommand::new("move", "m", move_lines)
        .with_doc("Move lines below line N: :[range]m N (0 = to the top)")
        .with_aliases(&["move-lines"])
        .with_args(),
    ExCommand::new("copy", "co", copy_lines)
        .with_doc("Copy lines below line N: :[range]t N")
        .with_aliases(&["t", "copy-lines"])
        .with_args(),
    ExCommand::new("join", "j", join)
        .with_doc("Join lines: :[range]j")
        .with_aliases(&["join-lines"])
        .with_args(),
    ExCommand::new("substitute", "s", substitute::substitute)
        .with_doc("Replace matches: :[range]s/pattern/replacement/[gIicn]")
        .with_args(),
    ExCommand::new("&", "&", substitute::repeat_substitute)
        .with_doc("Repeat the last :s (:&& keeps its flags)")
        .with_aliases(&["repeat-substitute"])
        .with_args(),
    ExCommand::new("global", "g", global)
        .with_doc("Run a command on lines that match: :[range]g/pattern/command")
        .with_bang()
        .with_args(),
    ExCommand::new("vglobal", "v", vglobal)
        .with_doc("Run a command on lines that do not match: :[range]v/pattern/command")
        .with_args(),
    ExCommand::new("normal", "norm", normal)
        .with_doc("Run normal-mode keys on each line: :[range]norm keys")
        .with_bang()
        .with_args(),
    ExCommand::new(">", ">", shift_right)
        .with_doc("Indent lines (one level per >): :[range]>")
        .with_aliases(&["indent"])
        .with_args(),
    ExCommand::new("<", "<", shift_left)
        .with_doc("Remove one indent level per <: :[range]<")
        .with_aliases(&["dedent"])
        .with_args(),
    ExCommand::new("reflow", "ref", reflow)
        .with_doc("Reflow lines to textwidth (or width): :[range]reflow [width]")
        .with_aliases(&["gq"])
        .with_args(),
];

/// The register name in the arguments of `:d x` and `:y x`.
fn register_arg(args: &ExArgs) -> Option<char> {
    args.args.trim().chars().next()
}

fn del(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let lines = args.lines(editor);
    let range = OpRange::whole_lines(&editor.current().1.text, lines.start, lines.end);
    editor.register = register_arg(args);
    run_operator(editor, Operator::Delete, OpRanges::single(range));
    editor.register = None;
    Ok(())
}

fn yank(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let lines = args.lines(editor);
    let text = &editor.current().1.text;
    let yank = yank_text(text, OpRange::whole_lines(text, lines.start, lines.end));
    editor
        .registers
        .set(register_arg(args), yank, YankKind::Yank);
    Ok(())
}

/// The target of `:m` and `:t`: a line, or `None` for "above line 1" (`0`).
fn target_line(editor: &Editor, args: &ExArgs) -> Result<Option<usize>, String> {
    let arg = args.args.trim();
    if arg == "0" {
        return Ok(None);
    }
    let (view, doc) = editor.current();
    let ctx = RangeCtx {
        text: &doc.text,
        line: doc
            .text
            .char_to_line(view.cursors.primary().pos.min(doc.text.len_chars())),
        marks: &doc.marks,
        last_search: editor.search.as_ref().map(|s| &s.pattern),
    };
    let mut rest = arg;
    address(&mut rest, &ctx, ctx.line).map(Some)
}

/// The lines `first..=last` of the text, without line breaks.
fn line_texts(editor: &Editor, first: usize, last: usize) -> Vec<String> {
    let text = &editor.current().1.text;
    (first..=last).map(|line| line_text(text, line)).collect()
}

/// Replace lines `first..=last` with `lines`, as one change. The line break
/// after `last` stays as it was. Put the cursor on line `cursor_line`.
fn replace_lines(
    editor: &mut Editor,
    first: usize,
    last: usize,
    lines: &[String],
    cursor_line: usize,
) {
    let (view, doc) = editor.current_mut();
    let text = &doc.text;
    let start = text.line_to_char(first);
    let end = line_end_char(text, last);
    let edit = Edit::replace(start..end, lines.join("\n"));
    doc.apply_edits([edit], &mut view.cursors);
    let line = cursor_line.min(last_line(&doc.text));
    let pos = crate::commands::first_non_blank_at(&doc.text, doc.text.line_to_char(line));
    *view.cursors.primary_mut() = Cursor::at(pos);
}

fn move_lines(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let LineRange { start, end } = args.lines(editor);
    let target = target_line(editor, args)?;
    if target.is_some_and(|t| t >= start && t < end) {
        return Err("E134: Cannot move a range of lines into itself".to_string());
    }
    let count = end - start + 1;
    let (first, last) = match target {
        Some(t) if t >= end => (start, t),
        Some(t) => (t + 1, end),
        None => (0, end),
    };
    if first > last || (first == start && last == end) {
        return Ok(());
    }
    let mut lines = line_texts(editor, first, last);
    let moved: Vec<String> = if first == start {
        lines.drain(..count).collect()
    } else {
        lines.drain(lines.len() - count..).collect()
    };
    let at = if first == start { lines.len() } else { 0 };
    lines.splice(at..at, moved);
    let cursor = first + at + count - 1;
    replace_lines(editor, first, last, &lines, cursor);
    Ok(())
}

fn copy_lines(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let LineRange { start, end } = args.lines(editor);
    let target = target_line(editor, args)?;
    let copied = line_texts(editor, start, end);
    let at = target.unwrap_or(0);
    let mut lines = line_texts(editor, at, at);
    let offset = usize::from(target.is_some());
    lines.splice(offset..offset, copied.iter().cloned());
    replace_lines(editor, at, at, &lines, at + offset + copied.len() - 1);
    Ok(())
}

fn join(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let LineRange { start, end } = args.lines(editor);
    let (view, doc) = editor.current_mut();
    *view.cursors.primary_mut() = Cursor::at(doc.text.line_to_char(start));
    crate::commands::edit::join(editor, end - start + 1, false);
    Ok(())
}

fn shift(editor: &mut Editor, args: &ExArgs, op: Operator) -> Result<(), String> {
    let lines = args.lines(editor);
    let levels = 1 + args.args.chars().filter(|&c| c == '>' || c == '<').count();
    for _ in 0..levels {
        let range = OpRange::whole_lines(&editor.current().1.text, lines.start, lines.end);
        run_operator(editor, op, OpRanges::single(range));
    }
    Ok(())
}

fn shift_right(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    shift(editor, args, Operator::Indent)
}

fn shift_left(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    shift(editor, args, Operator::Dedent)
}

fn reflow(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let width = parse_reflow_width(&args.args)?;
    let (first, last) = if let Some(range) = args.range {
        (range.start, range.end)
    } else {
        let line = cursor_line(editor);
        let doc = editor.current().1;
        let markdown = doc.line_language(line) == Some("markdown");
        let Some(bounds) = crate::core::reflow::paragraph_bounds(&doc.text, line, markdown) else {
            return Ok(());
        };
        bounds
    };
    crate::commands::operators::reflow_lines(editor, first, last, width);
    Ok(())
}

/// Parse the optional width argument of `:reflow [width]`.
fn parse_reflow_width(raw: &str) -> Result<Option<usize>, String> {
    let arg = raw.trim();
    if arg.is_empty() {
        return Ok(None);
    }
    let n: usize = arg
        .parse()
        .map_err(|_| format!("E474: Invalid argument: {arg}"))?;
    if n == 0 {
        return Err(format!("E474: Invalid argument: {arg}"));
    }
    Ok(Some(n))
}

/// `:normal keys`: the app sends the keys, on each line of the range.
#[expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]
fn normal(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let lines = args.range.map(|r| (r.start, r.end));
    editor.ex_requests.push(ExRequest::Normal {
        lines,
        keys: args.args.clone(),
    });
    Ok(())
}

fn global(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    global_impl(editor, args, !args.bang)
}

fn vglobal(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    global_impl(editor, args, false)
}

/// `:g/pat/cmd` (`matching`) and `:v/pat/cmd`: track the lines, then the
/// app runs `cmd` on each of them.
fn global_impl(editor: &mut Editor, args: &ExArgs, matching: bool) -> Result<(), String> {
    let mut chars = args.args.chars();
    let delim = chars.next().ok_or("E476: Invalid command")?;
    let rest: String = chars.collect();
    let (body, command) = rest.split_once(delim).unwrap_or((&rest, ""));
    let pattern = if body.is_empty() {
        editor
            .search
            .as_ref()
            .map(|s| s.pattern.clone())
            .ok_or("E35: No previous regular expression")?
    } else {
        Pattern::new(body)?
    };
    let range = args.range.unwrap_or(LineRange {
        start: 0,
        end: last_line(&editor.current().1.text),
    });
    let doc = editor.current_mut().1;
    doc.tracked = (range.start..=range.end)
        .filter(|&l| matches_in_line(&doc.text, l, &pattern).is_empty() != matching)
        .map(|l| doc.text.line_to_char(l))
        .collect();
    editor.registers.last_search = pattern.source().to_string();
    editor.search = Some(SearchState {
        pattern,
        forward: true,
    });
    let command = if command.trim().is_empty() {
        String::new()
    } else {
        command.to_string()
    };
    editor.ex_requests.push(ExRequest::Global { command });
    Ok(())
}
