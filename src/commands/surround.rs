//! Surround commands: `s{motion}{c}`, `ss{c}`, `S{c}`, `ds{c}`,
//! `cs{old}{new}`, and visual `s{c}` and `S{c}`.
//!
//! `core::surround` gives the delimiters for a char and finds the
//! delimiters around a position. This module turns them into edits, one
//! changeset for all cursors, so each command is one undo step.
//!
//! `replace` does all three jobs: `ds` puts empty text in the place of the
//! delimiters, and `s` replaces empty delimiters at the two ends of a range.
//!
//! With `t`, the tag comes from a prompt (prefix `<`). The command stores
//! its delimiters in `Editor::surround_request`, and `submit_tag` finishes
//! it after `<CR>`.

use ropey::Rope;

use super::operators::run_operator;
use super::visual::{exit, selection_ranges};
use super::{Operator, cmdline};
use crate::command;
use crate::core::changeset::Edit;
use crate::core::cursor::Cursors;
use crate::core::op_range::{OpRange, OpRanges};
use crate::core::position::{clamp_normal, line_end_char};
use crate::core::surround::{Delimiters, find_delimiters, pair_for, tag_pair};
use crate::editor::Editor;

command!(
    delete_surround,
    "Delete the delimiters around the cursor (ds{c})",
    |cx| {
        if let Some(c) = cx.char_arg {
            delete(cx.editor, c);
        }
    }
);

command!(
    change_surround,
    "Change the delimiters around the cursor (cs{old}{new})",
    |cx| {
        if let (Some(old), Some(new)) = (cx.char_arg, cx.char_arg2) {
            change(cx.editor, old, new);
        }
    }
);

command!(
    visual_surround,
    "Add delimiters around the selection (s{c}, S{c})",
    |cx| {
        let ranges = selection_ranges(cx.editor);
        exit(cx.editor);
        // A block that is right of the text of its lines selects nothing.
        if ranges.list.is_empty() {
            cx.editor.failed = true;
            return;
        }
        cx.editor.op_char = cx.char_arg;
        run_operator(cx.editor, Operator::Surround, ranges);
    }
);

/// The surround operator: add the delimiters of `Editor::op_char` around
/// each range. `run_operator` calls this, so the ranges do not overlap.
pub fn add(editor: &mut Editor, ranges: &OpRanges) {
    let Some(c) = editor.op_char else { return };
    let text = &editor.current().1.text;
    let ends = ranges.list.iter().map(|r| ends_of(text, *r)).collect();
    replace_with(editor, ends, c);
}

/// The empty delimiters at the two ends of the text that the surround
/// covers. A linewise range covers its lines without the indent and the
/// line break. A charwise range drops its trailing white space.
fn ends_of(text: &Rope, range: OpRange) -> Delimiters {
    let (start, end) = if range.linewise {
        let start = super::first_non_blank_at(text, range.start);
        // Not `OpRange::lines`: for an empty range at the end of the text,
        // `close` goes after the last line break.
        let last = text.char_to_line(range.end.saturating_sub(1).max(range.start));
        (start, line_end_char(text, last).max(start))
    } else {
        let mut end = range.end;
        while end > range.start && text.char(end - 1).is_whitespace() {
            end -= 1;
        }
        (range.start, end)
    };
    Delimiters {
        open: start..start,
        close: end..end,
    }
}

/// The delimiters of kind `c` around each cursor, sorted, without
/// duplicates. Fails (and sets `Editor::failed`) if a cursor has none.
fn delimiters(editor: &mut Editor, c: char) -> Option<Vec<Delimiters>> {
    let (view, doc) = editor.current();
    let found: Option<Vec<Delimiters>> = view
        .cursors
        .iter()
        .map(|cur| find_delimiters(&doc.text, cur.pos, c))
        .collect();
    let Some(mut found) = found else {
        editor.failed = true;
        return None;
    };
    found.sort_by_key(|d| d.open.start);
    found.dedup();
    Some(found)
}

/// `ds{c}`.
fn delete(editor: &mut Editor, c: char) {
    if let Some(found) = delimiters(editor, c) {
        replace(editor, &found, &(String::new(), String::new()));
    }
}

/// `cs{old}{new}`.
fn change(editor: &mut Editor, old: char, new: char) {
    if let Some(found) = delimiters(editor, old) {
        replace_with(editor, found, new);
    }
}

/// Replace each pair of delimiters with the pair that `c` stands for. For
/// `t`, ask for the tag first.
fn replace_with(editor: &mut Editor, found: Vec<Delimiters>, c: char) {
    if c == 't' {
        editor.surround_request = Some(found);
        cmdline::open(editor, '<');
    } else {
        replace(editor, &found, &pair_for(c));
    }
}

/// Replace each pair of delimiters with `open` and `close`. The cursors
/// go to the start of each new `open`. One cursor stays one: for a block, it
/// goes to the first line.
fn replace(editor: &mut Editor, found: &[Delimiters], (open, close): &(String, String)) {
    let mut edits = Vec::new();
    for d in found {
        edits.push((Edit::replace(d.open.clone(), open), true));
        edits.push((Edit::replace(d.close.clone(), close), false));
    }
    // With nested pairs, an inner pair is between the two edits of the outer
    // one. The sort is stable, so edits at one position keep their order.
    edits.sort_by_key(|(edit, _)| edit.start);
    let (edits, is_open): (Vec<Edit>, Vec<bool>) = edits.into_iter().unzip();
    let (view, doc) = editor.current_mut();
    let keep = if view.cursors.len() == 1 {
        1
    } else {
        found.len()
    };
    let starts = doc.apply_edits(edits, &mut view.cursors);
    let opens = starts.iter().zip(is_open).filter(|(_, open)| *open);
    let clamped: Vec<usize> = opens
        .take(keep)
        .map(|(&start, _)| clamp_normal(&doc.text, start))
        .collect();
    view.cursors = Cursors::from_positions(&clamped, 0);
}

/// `<CR>` in the tag prompt: finish the waiting surround with the tag.
pub fn submit_tag(editor: &mut Editor, tag: &str) {
    if let Some(found) = editor.surround_request.take()
        && !tag.trim().is_empty()
    {
        replace(editor, &found, &tag_pair(tag));
    }
}
