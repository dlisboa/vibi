//! Surround commands: `s{motion}{c}`, `ss{c}`, `S{c}`, `ds{c}`,
//! `cs{old}{new}`, and visual `s{c}` and `S{c}`.
//!
//! `core::surround` gives the delimiters for a char and finds the
//! delimiters around a position. This module turns them into edits, one
//! changeset for all cursors, so each command is one undo step.
//!
//! With `t`, the tag comes from a prompt (prefix `<`). The command stores
//! its ranges in `Editor::surround_request`, and `submit_tag` finishes it
//! after `<CR>`.

use super::cmdline;
use super::visual::{exit, selection_ranges};
use crate::command;
use crate::core::changeset::Edit;
use crate::core::cursor::Cursors;
use crate::core::op_range::{OpRange, OpRanges};
use crate::core::position::{clamp_normal, line_end_char};
use crate::core::surround::{Delimiters, find_delimiters, pair_for, tag_pair};
use crate::editor::{Editor, SurroundRequest};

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
        cx.editor.op_char = cx.char_arg;
        add(cx.editor, &ranges);
    }
);

/// The surround operator: add the delimiters of `Editor::op_char` around
/// each range. A linewise range covers its lines without the indent and
/// the line break. A charwise range drops its trailing white space.
pub fn add(editor: &mut Editor, ranges: &OpRanges) {
    let Some(c) = editor.op_char else { return };
    let spans: Vec<(usize, usize)> = ranges.list.iter().map(|r| span_of(editor, *r)).collect();
    if c == 't' {
        editor.surround_request = Some(SurroundRequest::Add(spans));
        return cmdline::open(editor, '<');
    }
    add_pair(editor, &spans, &pair_for(c));
}

/// The text that the surround covers for one operator range.
fn span_of(editor: &Editor, range: OpRange) -> (usize, usize) {
    let text = &editor.current().1.text;
    if range.linewise {
        let start = super::first_non_blank_at(text, range.start);
        // Not `OpRange::lines`: for an empty range at the end of the text,
        // `close` goes after the last line break.
        let last = text.char_to_line(range.end.saturating_sub(1).max(range.start));
        return (start, line_end_char(text, last).max(start));
    }
    let mut end = range.end;
    while end > range.start && text.char(end - 1).is_whitespace() {
        end -= 1;
    }
    (range.start, end)
}

/// Insert `open` and `close` around each span. The cursors go to the start
/// of each `open`.
fn add_pair(editor: &mut Editor, spans: &[(usize, usize)], (open, close): &(String, String)) {
    let mut edits = Vec::new();
    for &(start, end) in spans {
        edits.push(Edit::insert(start, open));
        edits.push(Edit::insert(end, close));
    }
    let starts: Vec<usize> = spans.iter().map(|&(start, _)| start).collect();
    apply_at(editor, edits, &starts);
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
    let Some(found) = delimiters(editor, old) else {
        return;
    };
    if new == 't' {
        editor.surround_request = Some(SurroundRequest::Replace(found));
        return cmdline::open(editor, '<');
    }
    replace(editor, &found, &pair_for(new));
}

/// Replace each pair of delimiters with `open` and `close`. The cursors
/// go to the start of each new `open`.
fn replace(editor: &mut Editor, found: &[Delimiters], (open, close): &(String, String)) {
    let mut edits = Vec::new();
    for d in found {
        edits.push(Edit::replace(d.open.clone(), open));
        edits.push(Edit::replace(d.close.clone(), close));
    }
    let starts: Vec<usize> = found.iter().map(|d| d.open.start).collect();
    apply_at(editor, edits, &starts);
}

/// Apply `edits` as one change, and put a cursor at each of `starts`.
fn apply_at(editor: &mut Editor, edits: Vec<Edit>, starts: &[usize]) {
    let (view, doc) = editor.current_mut();
    let starts = doc.apply_edits_and_map(edits, &mut view.cursors, starts);
    let clamped: Vec<usize> = starts.iter().map(|&s| clamp_normal(&doc.text, s)).collect();
    view.cursors = Cursors::from_positions(&clamped, 0);
}

/// `<CR>` in the tag prompt: finish the waiting surround with the tag.
pub fn submit_tag(editor: &mut Editor, tag: &str) {
    let Some(request) = editor.surround_request.take() else {
        return;
    };
    if tag.trim().is_empty() {
        return;
    }
    let pair = tag_pair(tag);
    match request {
        SurroundRequest::Add(spans) => add_pair(editor, &spans, &pair),
        SurroundRequest::Replace(found) => replace(editor, &found, &pair),
    }
}
