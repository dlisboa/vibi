//! Widen and narrow the selection: `<C-9>` and `<C-0>`.
//!
//! `<C-9>` asks the ladder (`core::widen::TextObjectLadder`) for the next
//! larger range at each cursor, and enters charwise visual mode, or
//! linewise for lines up to the end of the text (`VisualKind::of_range`).
//! Each cursor has its own stack of the ranges it passed through, in
//! `View::widen`. `<C-0>` finds the stack whose top is the cursor's
//! selection, pops it, and selects the range below. Below the first step
//! is the empty range of normal mode: `<C-0>` there leaves visual mode.
//!
//! A stack is matched by its top range, so a cursor that moved no longer
//! matches its stack. An edit clears all stacks: `View::widen` keeps the
//! history revision of the document, and a new revision drops the stacks.

use ropey::Rope;

use crate::command;
use crate::core::cursor::{Cursor, Cursors};
use crate::core::widen::{SelectionLadder, TextObjectLadder};
use crate::editor::Editor;
use crate::editor::mode::{Mode, VisualKind};
use crate::editor::view::WidenStacks;
use crate::syntax::objects::SyntaxLadder;

command!(
    widen,
    "Widen the selection to the next text object (<C-9>)",
    |cx| {
        step(cx.editor, true);
    }
);

command!(
    narrow,
    "Narrow the selection to the previous range of <C-9> (<C-0>)",
    |cx| {
        step(cx.editor, false);
    }
);

/// The selection of `cursor` as a range. Outside visual mode it is empty.
fn current_range(cursor: &Cursor, visual: bool) -> (usize, usize) {
    if visual {
        cursor.range()
    } else {
        (cursor.pos, cursor.pos)
    }
}

/// Widen (`out`) or narrow each cursor.
fn step(editor: &mut Editor, out: bool) {
    let visual = matches!(editor.mode, Mode::Visual(_));
    let (view, doc) = editor.current_mut();
    let revision = doc.history.revision();
    if view.widen.revision != revision {
        view.widen = WidenStacks {
            revision,
            stacks: Vec::new(),
        };
    }
    let mut stacks = std::mem::take(&mut view.widen.stacks);
    let mut next_stacks = Vec::new();
    for cursor in view.cursors.iter_mut() {
        let range = current_range(cursor, visual);
        let at = stacks.iter().position(|s| s.last() == Some(&range));
        let mut stack = at.map_or_else(|| vec![range], |i| stacks.swap_remove(i));
        if out {
            let next = match &doc.syntax {
                Some(syntax) => SyntaxLadder(syntax).expand(&doc.text, range),
                None => TextObjectLadder.expand(&doc.text, range),
            };
            if let Some(next) = next {
                stack.push(next);
            }
        } else if stack.len() > 1 {
            stack.pop();
        }
        let (start, end) = *stack.last().expect("a stack holds its first range");
        *cursor = select(start, end);
        next_stacks.push(stack);
    }
    view.widen.stacks = next_stacks;
    view.cursors.normalize();
    editor.mode = mode_of(&view.cursors, &doc.text);
}

/// The mode for the ranges of `cursors`. Without a selection, it is normal
/// mode. Only one selection can be linewise: all cursors share the mode.
fn mode_of(cursors: &Cursors, text: &Rope) -> Mode {
    if cursors.iter().all(|c| c.anchor.is_none()) {
        return Mode::Normal;
    }
    let (start, end) = cursors.primary().range();
    Mode::Visual(if cursors.len() == 1 {
        VisualKind::of_range(text, start, end)
    } else {
        VisualKind::Char
    })
}

/// The cursor for a range: a selection, or a point cursor if it is empty.
fn select(start: usize, end: usize) -> Cursor {
    if end > start {
        Cursor::selecting(start, end)
    } else {
        Cursor::at(start)
    }
}
