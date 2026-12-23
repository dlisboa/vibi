//! Operators with several cursors.
//!
//! `operators::operate` computes one range per cursor. With one range,
//! `run_ranges` calls `operators::run_operator`, the single-cursor path.
//! With several ranges, it applies all edits as **one** changeset, so one
//! `u` undoes the change at every cursor:
//!
//! 1. Sort the ranges and drop a range that overlaps the one before it.
//! 2. Store the text: one part per range (`Yank::parts`), so that `p` with
//!    the same number of cursors pastes each cursor its own part.
//! 3. Build the edits for the operator and apply them.
//! 4. Put one cursor at the start of each range, mapped through the
//!    change. The cursor of the primary range stays primary.

use super::Operator;
use super::operators::{OpRange, run_operator};
use crate::core::case::change_case;
use crate::core::changeset::{Assoc, ChangeSet, Edit};
use crate::core::cursor::{Cursor, Cursors};
use crate::core::indent::{IndentOp, indent_edit, indent_unit};
use crate::core::position::{clamp_normal, last_line};
use crate::editor::Editor;
use crate::editor::mode::Mode;
use crate::editor::register::{Yank, YankKind};

/// Run `op` on each range. The flag marks the range of the primary cursor.
pub fn run_ranges(editor: &mut Editor, op: Operator, ranges: Vec<(OpRange, bool)>) {
    let ranges = without_overlaps(ranges);
    if op == Operator::Surround {
        return super::surround::add(editor, &ranges);
    }
    if let [(range, _)] = ranges.as_slice() {
        return run_operator(editor, op, *range);
    }
    if matches!(op, Operator::Filter | Operator::Format) {
        let primary = ranges.iter().find(|(_, p)| *p).unwrap_or(&ranges[0]).0;
        return run_operator(editor, op, primary);
    }
    if matches!(op, Operator::Yank | Operator::Delete | Operator::Change) {
        store(editor, op, &ranges);
    }
    match op {
        Operator::Yank => set_cursors(
            editor,
            &ranges
                .iter()
                .map(|(r, p)| (r.start, *p))
                .collect::<Vec<_>>(),
            false,
        ),
        Operator::Delete => delete(editor, &ranges),
        Operator::Change => change(editor, &ranges),
        Operator::Lower | Operator::Upper | Operator::ToggleCase => case(editor, op, &ranges),
        Operator::Indent
        | Operator::Dedent
        | Operator::Reindent
        | Operator::Filter
        | Operator::Format
        | Operator::Surround => {
            indent(editor, op, &ranges);
        }
    }
}

/// Sort by start and drop each range that overlaps the range before it.
fn without_overlaps(mut ranges: Vec<(OpRange, bool)>) -> Vec<(OpRange, bool)> {
    ranges.sort_by_key(|(r, _)| r.start);
    let mut out: Vec<(OpRange, bool)> = Vec::new();
    for (range, primary) in ranges {
        match out.last_mut() {
            Some((last, last_primary)) if range.start < last.end => *last_primary |= primary,
            _ => out.push((range, primary)),
        }
    }
    out
}

/// Store the text of each range as one part of the yank.
fn store(editor: &mut Editor, op: Operator, ranges: &[(OpRange, bool)]) {
    let text = &editor.current().1.text;
    let parts: Vec<String> = ranges
        .iter()
        .map(|(r, _)| text.slice(r.start..r.end).to_string())
        .collect();
    let linewise = ranges.iter().all(|(r, _)| r.linewise);
    let yank = Yank {
        text: parts.join(if linewise { "" } else { "\n" }),
        linewise,
        parts,
    };
    let kind = if op == Operator::Yank {
        YankKind::Yank
    } else {
        YankKind::Delete
    };
    editor.registers.set(editor.register, yank, kind);
}

/// Apply `edits` as one changeset. Return it.
pub(super) fn apply(editor: &mut Editor, edits: Vec<Edit>) -> ChangeSet {
    let (view, doc) = editor.current_mut();
    let cs = ChangeSet::from_edits(doc.text.len_chars(), edits);
    doc.apply(cs.clone(), &mut view.cursors);
    cs
}

/// One cursor at each position; the flag marks the primary cursor. Each
/// position is clamped for normal mode unless `insert` is set.
pub(super) fn set_cursors(editor: &mut Editor, positions: &[(usize, bool)], insert: bool) {
    let (view, doc) = editor.current_mut();
    let len = doc.text.len_chars();
    let fix = |pos: usize| {
        if insert {
            pos.min(len)
        } else {
            clamp_normal(&doc.text, pos)
        }
    };
    let mut cursors = Cursors::single(fix(positions[0].0));
    for &(pos, primary) in &positions[1..] {
        if primary {
            cursors.push_primary(Cursor::at(fix(pos)));
        } else {
            cursors.push(Cursor::at(fix(pos)));
        }
    }
    cursors.normalize();
    view.cursors = cursors;
}

fn delete(editor: &mut Editor, ranges: &[(OpRange, bool)]) {
    let text = &editor.current().1.text;
    let len = text.len_chars();
    let ends_with_newline = len > 0 && text.char(len - 1) == '\n';
    // A linewise delete of the last line without a final line break takes
    // the line break before it.
    let takes_eol_before =
        |r: &OpRange| r.linewise && r.end == len && r.start > 0 && !ends_with_newline;
    let edits: Vec<Edit> = ranges
        .iter()
        .map(|(r, _)| Edit {
            start: r.start - usize::from(takes_eol_before(r)),
            end: r.end,
            text: None,
        })
        .collect();
    let cs = apply(editor, edits);
    let text = &editor.current().1.text;
    let cursor = |(r, primary): &(OpRange, bool)| {
        let pos = cs.map_pos(r.start, Assoc::Before);
        (
            if r.linewise {
                super::first_non_blank_at(text, pos)
            } else {
                pos
            },
            *primary,
        )
    };
    let positions: Vec<(usize, bool)> = ranges.iter().map(cursor).collect();
    set_cursors(editor, &positions, false);
}

fn change(editor: &mut Editor, ranges: &[(OpRange, bool)]) {
    let (view, doc) = editor.current_mut();
    doc.history.begin_session(&view.cursors);
    let edits: Vec<Edit> = ranges
        .iter()
        .map(|(r, _)| change_edit(&doc.text, *r))
        .collect();
    let starts: Vec<(usize, bool)> = edits
        .iter()
        .zip(ranges)
        .map(|(e, (_, p))| (e.start, *p))
        .collect();
    let cs = apply(editor, edits);
    let positions: Vec<(usize, bool)> = starts
        .into_iter()
        .map(|(s, p)| (cs.map_pos(s, Assoc::Before), p))
        .collect();
    set_cursors(editor, &positions, true);
    editor.mode = Mode::Insert;
}

/// The delete of `c` for one range. A linewise range keeps its indent and
/// its line break, as `cc` does.
fn change_edit(text: &ropey::Rope, r: OpRange) -> Edit {
    if !r.linewise {
        return Edit {
            start: r.start,
            end: r.end,
            text: None,
        };
    }
    let indent = text
        .slice(r.start..r.end)
        .chars()
        .take_while(|&c| c == ' ' || c == '\t')
        .count();
    let content_end = if r.end > r.start && text.char(r.end - 1) == '\n' {
        r.end - 1
    } else {
        r.end
    };
    Edit {
        start: (r.start + indent).min(content_end),
        end: content_end,
        text: None,
    }
}

fn case(editor: &mut Editor, op: Operator, ranges: &[(OpRange, bool)]) {
    let text = &editor.current().1.text;
    let edits: Vec<Edit> = ranges
        .iter()
        .map(|(r, _)| {
            let new = change_case(
                &text.slice(r.start..r.end).to_string(),
                op == Operator::Lower,
                op == Operator::Upper,
            );
            Edit {
                start: r.start,
                end: r.end,
                text: Some(new),
            }
        })
        .collect();
    apply(editor, edits);
    set_cursors(
        editor,
        &ranges
            .iter()
            .map(|(r, p)| (r.start, *p))
            .collect::<Vec<_>>(),
        false,
    );
}

fn indent(editor: &mut Editor, op: Operator, ranges: &[(OpRange, bool)]) {
    let doc = editor.current().1;
    let tab = editor.doc_indent_width(doc);
    let unit = indent_unit(editor.doc_expand_tab(doc), tab);
    let op = match op {
        Operator::Indent => IndentOp::Indent,
        Operator::Dedent => IndentOp::Dedent,
        _ => IndentOp::Reindent,
    };
    let text = &doc.text;
    let mut lines: Vec<usize> = ranges
        .iter()
        .flat_map(|(r, _)| {
            text.char_to_line(r.start)
                ..=text
                    .char_to_line(r.end.saturating_sub(1).max(r.start))
                    .min(last_line(text))
        })
        .collect();
    lines.dedup();
    let edits: Vec<Edit> = if op == IndentOp::Reindent {
        match crate::editor::indent::reindent(doc, &lines, &unit, tab) {
            Ok(edits) => edits,
            Err(message) => return editor.set_info(message),
        }
    } else {
        lines
            .iter()
            .filter_map(|&l| indent_edit(text, l, op, &unit, tab, ""))
            .collect()
    };
    let starts: Vec<(usize, bool)> = ranges.iter().map(|(r, p)| (r.start, *p)).collect();
    let cs = apply(editor, edits);
    let text = &editor.current().1.text;
    let positions: Vec<(usize, bool)> = starts
        .into_iter()
        .map(|(s, p)| {
            (
                super::first_non_blank_at(text, cs.map_pos(s, Assoc::Before)),
                p,
            )
        })
        .collect();
    set_cursors(editor, &positions, false);
}
