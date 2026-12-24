//! Marks and the jumplist: `m{a-z}`, `<C-o>`, `<C-i>`.
//!
//! Marks are stored in the document (`editor::marks`), so that every
//! edit maps them (see `Document::apply`). `'x` and `` `x `` are motions
//! (`Motion::Mark`). The special marks are `'` (the position before the
//! last jump, set by `Editor::push_jump`) and `.` (the last change).
//!
//! The jumplist holds the positions before jumps (`editor::jumplist`).
//! `<C-o>` goes back, `<C-i>` (or `<Tab>`) goes forward. The first `<C-o>`
//! also adds the current position, so that `<C-i>` can return to it.
//!
//! An entry can name another buffer or a help page. A step shows that
//! buffer: in the window that shows it already, else in the focused
//! window. A help page whose document is gone shows again from its file.
//! A step skips an entry whose buffer is deleted.

use super::help;
use crate::command;
use crate::core::cursor::Cursor;
use crate::core::position::clamp_normal;
use crate::editor::document::DocId;
use crate::editor::{Editor, Jump};
use crate::help::file;

command!(
    set_mark,
    "Set a mark at the cursor (m{a-z} or m{A-Z})",
    |cx| {
        if let Some(name) = cx.char_arg.filter(char::is_ascii_alphabetic) {
            let (view, doc) = cx.editor.current_mut();
            doc.marks.set(name, view.cursors.primary().pos);
        }
    }
);

command!(
    jump_back,
    "Go to the previous position in the jumplist (<C-o>)",
    |cx| {
        for _ in 0..cx.count_or(1) {
            if !step_back(cx.editor) {
                break;
            }
        }
    }
);

command!(
    jump_forward,
    "Go to the next position in the jumplist (<C-i>)",
    |cx| {
        for _ in 0..cx.count_or(1) {
            if !step_forward(cx.editor) {
                break;
            }
        }
    }
);

/// One `<C-o>`. Return false at the start of the list. If the first
/// `<C-o>` finds no older entry, the index stays at the end, so that the
/// next `<C-o>` records the place again.
fn step_back(editor: &mut Editor) -> bool {
    let at_end = editor.jump_index >= editor.jumps.len();
    if at_end {
        editor.push_jump();
        editor.jump_index = editor.jumps.len() - 1;
    }
    let target = (0..editor.jump_index)
        .rev()
        .find(|i| can_go_to(editor, &editor.jumps[*i]));
    let moved = target.is_some_and(|i| go_to_entry(editor, i));
    if !moved && at_end {
        editor.jump_index = editor.jumps.len();
    }
    moved
}

/// One `<C-i>`. Return false at the end of the list.
fn step_forward(editor: &mut Editor) -> bool {
    let target =
        (editor.jump_index + 1..editor.jumps.len()).find(|i| can_go_to(editor, &editor.jumps[*i]));
    target.is_some_and(|i| go_to_entry(editor, i))
}

/// True if `jump` has an open document, or a help file that can show
/// again. Steps skip the other entries: their buffer is deleted.
fn can_go_to(editor: &Editor, jump: &Jump) -> bool {
    editor.jump_doc(jump).is_some() || jump.help.as_deref().is_some_and(|p| file(p).is_some())
}

/// Go to entry `i` of the jump list and make it the current entry.
fn go_to_entry(editor: &mut Editor, i: usize) -> bool {
    editor.jump_index = i;
    let jump = editor.jumps[i].clone();
    let shown = editor.jump_doc(&jump);
    let reopened = || {
        jump.help
            .as_deref()
            .and_then(|p| help::show_page(editor, p))
    };
    let Some(doc) = shown.or_else(reopened) else {
        return false;
    };
    show(editor, doc);
    let (view, doc) = editor.current_mut();
    *view.cursors.primary_mut() = Cursor::at(clamp_normal(&doc.text, jump.pos));
    true
}

/// Make document `id` current. If another window shows it, go to that
/// window (for example, from a help window back to the file). Else show
/// it in the focused window.
fn show(editor: &mut Editor, id: DocId) {
    if editor.current().1.id == id {
        return;
    }
    let other = editor.views.values().find(|v| v.doc == id).map(|v| v.id);
    match other {
        Some(view) => editor.set_focus(view),
        None => editor.show_doc(id),
    }
}
