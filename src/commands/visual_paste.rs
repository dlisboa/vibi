//! Visual `p` and `P`: replace the selection with the text of a register.
//!
//! The selection and the yank each have a kind. If the kinds differ, the
//! new text gets the line breaks that keep whole lines whole:
//!
//! | Selection | Yank | New text |
//! |---|---|---|
//! | chars | chars | the text |
//! | chars | lines | a line break, then the lines: the text splits the line |
//! | lines | chars | the text, then a line break |
//! | lines | lines | the lines |
//!
//! A block has a path of its own (`paste_over_block`). Several cursors
//! follow the rule of `p`: each pastes its own part of the yank, if there
//! is one part per selection.

use ropey::Rope;

use super::edit::paste_lines_edit;
use super::first_non_blank_at;
use super::operators::{place_cursors, yank_ranges};
use super::visual::{block_yank, exit, selected_rows, selection_ranges, set_cursor};
use crate::command;
use crate::core::changeset::Edit;
use crate::core::op_range::{OpRange, OpRanges};
use crate::core::position::clamp_normal;
use crate::core::selection::{Span, VisualKind};
use crate::editor::Editor;
use crate::editor::mode::Mode;
use crate::editor::register::{Yank, YankKind};

command!(
    visual_paste,
    "Replace the selection with the register; the old text goes to the register",
    |cx| {
        let Some(yank) = cx.editor.registers.get(cx.register) else {
            return;
        };
        let count = cx.count_or(1);
        if cx.editor.mode == Mode::Visual(VisualKind::Block) {
            let rows = selected_rows(cx.editor);
            exit(cx.editor);
            paste_over_block(cx.editor, &rows, &yank, count);
        } else {
            let ranges = selection_ranges(cx.editor).without_overlaps();
            exit(cx.editor);
            paste_over(cx.editor, &ranges, &yank, count);
        }
    }
);

/// Replace each range of chars or lines with `count` copies of the yank.
/// The cursors go to the last new char, or to the first new line.
fn paste_over(editor: &mut Editor, ranges: &OpRanges, yank: &Yank, count: usize) {
    let (view, doc) = editor.current_mut();
    let old = yank_ranges(&doc.text, &ranges.list);
    let (mut edits, mut offsets) = (Vec::new(), Vec::new());
    for (i, range) in ranges.list.iter().enumerate() {
        let part = yank.part(i, ranges.list.len());
        let (new, offset) = new_text(&doc.text, *range, part, yank.linewise, count);
        edits.push(Edit::replace(range.start..range.end, new));
        offsets.push(offset);
    }
    let starts = doc.apply_edits_and_map(edits, &mut view.cursors, &ranges.starts());
    let whole_lines = yank.linewise || old.linewise;
    let cursor_at = |(start, offset): (&usize, &usize)| {
        if whole_lines {
            first_non_blank_at(&doc.text, start + offset)
        } else {
            clamp_normal(&doc.text, start + offset)
        }
    };
    let positions: Vec<usize> = starts.iter().zip(&offsets).map(cursor_at).collect();
    place_cursors(view, &positions, ranges.primary);
    editor.registers.set(None, old, YankKind::Delete);
}

/// The text that goes in the place of `range` (see the table in the module
/// doc), and the offset of the cursor in it. If `range` ends with a last
/// line that has no line break, the new text has none too.
fn new_text(text: &Rope, range: OpRange, s: &str, linewise: bool, count: usize) -> (String, usize) {
    if !range.linewise && linewise {
        return (format!("\n{}", s.repeat(count)), 1);
    }
    if !range.linewise {
        let new = s.repeat(count);
        let last = new.chars().count().saturating_sub(1);
        return (new, last);
    }
    let line_break = if linewise { "" } else { "\n" };
    let mut new = format!("{s}{line_break}").repeat(count);
    if range.start < range.end && text.char(range.end - 1) != '\n' {
        new.pop();
    }
    (new, 0)
}

/// Replace a block with `count` copies of the yank, as Vim does:
///
/// - Chars without a line break go on each of the `rows`.
/// - Chars with a line break go on the first row.
/// - Lines go below the block.
fn paste_over_block(editor: &mut Editor, rows: &[Span], yank: &Yank, count: usize) {
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
        return;
    };
    let (view, doc) = editor.current_mut();
    let old = block_yank(&doc.text, rows);
    let new = yank.text.repeat(count);
    let on_each = !yank.linewise && !new.contains('\n');
    let on_row = |i: usize| (on_each || (i == 0 && !yank.linewise)).then(|| new.clone());
    let edits = rows.iter().enumerate().map(|(i, row)| Edit {
        start: row.start,
        end: row.end,
        text: on_row(i),
    });
    let mut edits: Vec<Edit> = edits.collect();
    let pos = if yank.linewise {
        let (lines, offset) = paste_lines_edit(&doc.text, last.start, &new, true);
        let at = lines.start;
        edits.push(lines);
        let at = doc.apply_edits_and_map(edits, &mut view.cursors, &[at])[0];
        first_non_blank_at(&doc.text, at + offset)
    } else {
        doc.apply_edits(edits, &mut view.cursors);
        first.start + new.chars().count().saturating_sub(1)
    };
    set_cursor(editor, pos);
    if let Some(old) = old {
        editor.registers.set(None, old, YankKind::Delete);
    }
}
