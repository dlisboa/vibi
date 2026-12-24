//! The edit guard: which commands change the text.
//!
//! A buffer that is not modifiable (`Document::modifiable`) refuses these
//! commands with `editor::NOT_MODIFIABLE`. The guard is at the few places
//! that all edits pass through:
//!
//! - `commands::execute`: keys, macros and `:normal` (`changes_text`).
//! - `commands::ex::run`: ex commands (`ex_changes_text`).
//! - `search::submit`: an operator with a search motion (`d/foo<CR>`).
//! - the app: `.`, a bracketed paste, and `<C-o>` back to insert mode.
//!   A key in insert or replace mode in such a buffer (after a jump that
//!   `<C-o>` started) ends the mode. A mouse click into such a buffer
//!   ends it too.
//!
//! All other commands (motions, yank, search, windows, other ex
//! commands) work as usual. `:g` and `:normal` need no guard: each
//! command or key that they run passes through the guard.

use crate::commands::{Command, Operator, comment, edit, insert, leader, lsp, normal, replace};
use crate::commands::{surround, visual, visual_paste};
use crate::input::pending::Resolution;

/// The commands that change the text, or that enter insert or replace
/// mode. Operators are not here: each operator except `y` changes the
/// text.
pub static EDITS: &[&Command] = &[
    &edit::delete_char,
    &edit::delete_char_before,
    &edit::delete_to_eol,
    &edit::change_to_eol,
    &edit::replace_char,
    &edit::paste_after,
    &edit::paste_before,
    &edit::join_lines,
    &edit::join_lines_raw,
    &edit::undo,
    &edit::redo,
    &edit::earlier,
    &edit::later,
    &edit::toggle_case_char,
    &edit::increment,
    &edit::decrement,
    &edit::insert_at_last_insert,
    &comment::toggle_comment,
    &comment::visual_toggle_comment,
    &insert::insert_before,
    &insert::insert_after,
    &insert::insert_line_start,
    &insert::insert_line_end,
    &insert::open_below,
    &insert::open_above,
    &replace::enter_replace,
    &visual::visual_delete,
    &visual::visual_change,
    &visual::visual_lower,
    &visual::visual_upper,
    &visual::visual_toggle_case,
    &visual::visual_replace,
    &visual::visual_join,
    &visual_paste::visual_paste,
    &visual::visual_indent,
    &visual::visual_dedent,
    &visual::visual_reindent,
    &visual::visual_format,
    &visual::block_insert,
    &visual::block_append,
    &surround::delete_surround,
    &surround::change_surround,
    &surround::visual_surround,
    &leader::clipboard_paste,
    &normal::repeat_substitute,
    &lsp::rename,
    &lsp::code_actions,
];

/// The ex commands that change the text, by `ExCommand::name`. `:!` is
/// not here: it changes the text only with a range (`ex_changes_text`).
const EX_EDITS: [&str; 11] = [
    "delete",
    "move",
    "copy",
    "join",
    "substitute",
    "&",
    ">",
    "<",
    "read",
    "format",
    "reflow",
];

/// True if `what` changes the text or enters insert or replace mode.
pub fn changes_text(what: &Resolution) -> bool {
    match what {
        Resolution::Command(command) => EDITS.contains(command),
        Resolution::OperatorMotion(op, _)
        | Resolution::OperatorLine(op)
        | Resolution::OperatorObject(op, ..) => *op != Operator::Yank,
        Resolution::Motion(_) | Resolution::SelectObject(..) | Resolution::Search { .. } => false,
    }
}

/// True if the ex command `name` changes the text. `ranged` is true if
/// the user typed a range: then `:!` filters the lines.
pub fn ex_changes_text(name: &str, ranged: bool) -> bool {
    EX_EDITS.contains(&name) || (name == "!" && ranged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yank_and_motions_do_not_change_text() {
        assert!(!changes_text(&Resolution::OperatorLine(Operator::Yank)));
        assert!(changes_text(&Resolution::OperatorLine(Operator::Delete)));
        assert!(changes_text(&Resolution::Command(&edit::undo)));
        assert!(!changes_text(&Resolution::Command(&edit::yank_line)));
    }

    #[test]
    fn bang_changes_text_only_with_a_range() {
        assert!(ex_changes_text("!", true));
        assert!(!ex_changes_text("!", false));
        assert!(ex_changes_text("substitute", false));
        assert!(!ex_changes_text("write", false));
    }
}
