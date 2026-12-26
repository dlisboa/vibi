//! Replace mode (`R`): typed chars overwrite the chars under the cursor.
//!
//! At the end of a line, typed chars are added. `<BS>` goes back one char
//! and restores the char that was there (`Editor::replace_stack`), or
//! removes a char that replace mode added. `<Esc>` ends the mode as
//! insert mode does: one undo step, and the cursor moves one char left.

use crate::command;
use crate::core::changeset::Edit;
use crate::core::position::line_end_char;
use crate::editor::Editor;
use crate::editor::mode::Mode;

command!(
    enter_replace,
    "Start replace mode: typed chars overwrite the text (R)",
    |cx| {
        let (view, doc) = cx.editor.current_mut();
        doc.history.begin_session(&view.cursors);
        cx.editor.replace_stack.clear();
        cx.editor.mode = Mode::Replace;
    }
);

/// Type `c` in replace mode.
pub fn type_char(editor: &mut Editor, c: char) {
    let (view, doc) = editor.current_mut();
    let pos = view.cursors.primary().pos.min(doc.text.len_chars());
    let old =
        (pos < line_end_char(&doc.text, doc.text.char_to_line(pos))).then(|| doc.text.char(pos));
    let end = if old.is_some() { pos + 1 } else { pos };
    doc.apply_edits([Edit::replace(pos..end, c)], &mut view.cursors);
    view.cursors.primary_mut().pos = pos + 1;
    editor.replace_stack.push(old);
}

/// `<BS>` in replace mode.
pub fn backspace(editor: &mut Editor) {
    let Some(old) = editor.replace_stack.pop() else {
        let (view, _) = editor.current_mut();
        let cursor = view.cursors.primary_mut();
        cursor.pos = cursor.pos.saturating_sub(1);
        return;
    };
    let (view, doc) = editor.current_mut();
    let pos = view.cursors.primary().pos;
    if pos == 0 {
        return;
    }
    let restore = old.map_or_else(String::new, String::from);
    doc.apply_edits([Edit::replace(pos - 1..pos, restore)], &mut view.cursors);
    view.cursors.primary_mut().pos = pos - 1;
}
