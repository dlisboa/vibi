//! The `<Space>` leader commands that are not in other modules.
//!
//! `<Space>y` and `<Space>p` are `y`/`p` with the clipboard register `+`
//! (`pbcopy`, `pbpaste`). The picker commands are in `pickers`.

use super::{Context, Operator, edit, operators, visual, visual_paste};
use crate::command;
use crate::editor::mode::Mode;

command!(
    clipboard_yank,
    "Yank the lines, or the selection, to the clipboard (<Space>y)",
    |cx| {
        use_clipboard(cx);
        if matches!(cx.editor.mode, Mode::Visual(_)) {
            (visual::visual_yank.run)(cx);
        } else {
            operators::operate_lines(cx.editor, Operator::Yank, cx.count);
        }
    }
);

command!(
    clipboard_paste,
    "Paste from the clipboard (<Space>p)",
    |cx| {
        use_clipboard(cx);
        if matches!(cx.editor.mode, Mode::Visual(_)) {
            (visual_paste::visual_paste.run)(cx);
        } else {
            (edit::paste_after.run)(cx);
        }
    }
);

command!(
    clear_highlight,
    "Clear the search highlight, as :nohlsearch (<C-l>)",
    |cx| {
        cx.editor.hlsearch = false;
    }
);

/// Make `+` the register of the command that runs next, as `"+` does.
fn use_clipboard(cx: &mut Context<'_>) {
    cx.editor.register = Some('+');
    cx.register = Some('+');
}
