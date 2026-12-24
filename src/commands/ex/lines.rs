//! Ex commands on lines: `:d :y :m :t :j :> :< :normal :g :v`.
//!
//! Each command acts on `ExArgs::lines` (the cursor line without a range).
//! `:normal` and `:g` need the app (to send keys, or to run more ex
//! commands), so they push an `ExRequest` and the app runs it after this
//! command returns.

use super::range::{LineRange, address};
use super::{ExArgs, ExCommand, last_search, range_ctx, substitute};
use crate::commands::edit::lines_below;
use crate::commands::operators::{run_operator, yank_text};
use crate::commands::{Operator, cursor_line, cursor_to_line};
use crate::core::change::Change;
use crate::core::changeset::Edit;
use crate::core::cursor::Cursor;
use crate::core::op_range::{OpRange, OpRanges};
use crate::core::position::{last_line, line_text};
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
    ExCommand::new("global", "g", |editor, args| {
        global(editor, args, !args.bang)
    })
    .with_doc("Run a command on lines that match: :[range]g/pattern/command")
    .with_bang()
    .with_args(),
    ExCommand::new("vglobal", "v", |editor, args| global(editor, args, false))
        .with_doc("Run a command on lines that do not match: :[range]v/pattern/command")
        .with_args(),
    ExCommand::new("normal", "norm", normal)
        .with_doc("Run normal-mode keys on each line: :[range]norm keys")
        .with_bang()
        .with_args(),
    ExCommand::new(">", ">", |editor, args| {
        shift(editor, args, Operator::Indent)
    })
    .with_doc("Indent lines (one level per >): :[range]>")
    .with_aliases(&["indent"])
    .with_args(),
    ExCommand::new("<", "<", |editor, args| {
        shift(editor, args, Operator::Dedent)
    })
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
    let pos = view.cursors.primary().pos.min(doc.text.len_chars());
    let line = doc.text.char_to_line(pos);
    let mut rest = arg;
    address(&mut rest, &range_ctx(editor, line), line).map(Some)
}

fn move_lines(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let LineRange { start, end } = args.lines(editor);
    let target = target_line(editor, args)?;
    if target.is_some_and(|t| t >= start && t < end) {
        return Err("E134: Cannot move a range of lines into itself".to_string());
    }
    // The lines go above line `before`.
    let before = target.map_or(0, |t| t + 1);
    if before == start || before == end + 1 {
        return Ok(());
    }
    let (view, doc) = editor.current_mut();
    let change = Change::move_lines(&doc.text, start..=end, before);
    doc.apply_change(change, &mut view.cursors);
    let last_moved = if before > end {
        before - 1
    } else {
        before + end - start
    };
    cursor_to_line(view, &doc.text, last_moved);
    Ok(())
}

fn copy_lines(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let LineRange { start, end } = args.lines(editor);
    let target = target_line(editor, args)?;
    let (view, doc) = editor.current_mut();
    let text = &doc.text;
    let copied: String = (start..=end)
        .map(|line| line_text(text, line) + "\n")
        .collect();
    let edit = match target {
        Some(line) => lines_below(text, line, &copied).0,
        None => Edit::insert(0, copied),
    };
    doc.apply_edits([edit], &mut view.cursors);
    let first_copied = target.map_or(0, |line| line + 1);
    cursor_to_line(view, &doc.text, first_copied + end - start);
    Ok(())
}

fn join(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let LineRange { start, end } = args.lines(editor);
    let (view, doc) = editor.current_mut();
    *view.cursors.primary_mut() = Cursor::at(doc.text.line_to_char(start));
    crate::commands::edit::join(editor, end - start + 1, false);
    Ok(())
}

/// `:>` and `:<`: change the indent of the lines by one level, and by one
/// more for each `>` or `<` in the arguments.
fn shift(editor: &mut Editor, args: &ExArgs, op: Operator) -> Result<(), String> {
    let lines = args.lines(editor);
    let levels = 1 + args.args.chars().filter(|&c| c == '>' || c == '<').count();
    for _ in 0..levels {
        let range = OpRange::whole_lines(&editor.current().1.text, lines.start, lines.end);
        run_operator(editor, op, OpRanges::single(range));
    }
    Ok(())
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
fn normal(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let lines = args.range.map(|r| (r.start, r.end));
    editor.ex_requests.push(ExRequest::Normal {
        lines,
        keys: args.args.clone(),
    });
    Ok(())
}

/// `:g/pat/cmd` (`matching`) and `:v/pat/cmd`: track the lines, then the
/// app runs `cmd` on each of them.
fn global(editor: &mut Editor, args: &ExArgs, matching: bool) -> Result<(), String> {
    let mut chars = args.args.chars();
    let delim = chars.next().ok_or("E476: Invalid command")?;
    let rest: String = chars.collect();
    let (body, command) = rest.split_once(delim).unwrap_or((&rest, ""));
    let pattern = if body.is_empty() {
        last_search(editor)?.clone()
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
