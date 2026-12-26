//! `:args`: show or set the argument list (`Editor::arglist`).

use super::files::expand_path;
use super::{ExArgs, ExCommand};
use crate::editor::Editor;

/// The commands of this module, in match order.
pub static COMMANDS: &[ExCommand] = &[ExCommand::new("args", "ar", args)
    .with_doc("Open files as buffers and show the first; alone, list them")
    .with_args()];

/// `:args {file ...}` makes the files the argument list, opens each one as
/// a buffer and shows the first in the window. The names are separated by
/// spaces; a leading `~/` is the home directory. `:args` alone shows the
/// list, with the current buffer's file in brackets.
fn args(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let paths: Vec<_> = args.args.split_whitespace().map(expand_path).collect();
    if paths.is_empty() {
        let line = editor
            .arglist_line()
            .unwrap_or_else(|| "The argument list is empty".to_string());
        editor.set_info(line);
        return Ok(());
    }
    let message = editor.open_args(&paths, None)?;
    editor.set_info(message);
    Ok(())
}
