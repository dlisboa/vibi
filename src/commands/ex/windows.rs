//! Ex commands for windows: `:sp :vs :new :vnew :close :only`.

use std::path::PathBuf;

use super::{ExArgs, ExCommand};
use crate::editor::Editor;
use crate::editor::layout::Dir;

/// The commands of this module, in match order.
pub static COMMANDS: &[ExCommand] = &[
    ExCommand::new("split", "sp", |editor, args| {
        split(editor, Dir::Horizontal, args)
    })
    .with_doc("Split the window, the new one below; with a file, show it there")
    .with_aliases(&["horizontal-split", "hsplit"])
    .with_args(),
    ExCommand::new("vsplit", "vs", |editor, args| {
        split(editor, Dir::Vertical, args)
    })
    .with_doc("Split the window, the new one on the right; with a file, show it there")
    .with_aliases(&["vertical-split"])
    .with_args(),
    ExCommand::new("new", "new", |editor, _| new(editor, Dir::Horizontal))
        .with_doc("Open a new window below with an empty buffer")
        .with_aliases(&["new-window"]),
    ExCommand::new("vnew", "vne", |editor, _| new(editor, Dir::Vertical))
        .with_doc("Open a new window on the right with an empty buffer")
        .with_aliases(&["new-vertical-window"]),
    ExCommand::new("close", "clo", close)
        .with_doc("Close the window (not the last one)")
        .with_aliases(&["window-close"])
        .with_bang(),
    ExCommand::new("only", "on", only)
        .with_doc("Close all other windows")
        .with_aliases(&["window-only"])
        .with_bang(),
];

/// `:split` and `:vsplit`: a new window with the same buffer, or with the
/// file in the arguments.
fn split(editor: &mut Editor, dir: Dir, args: &ExArgs) -> Result<(), String> {
    editor.split(dir, None);
    if !args.args.is_empty() {
        let message = editor.open_path(&PathBuf::from(args.args.trim()))?;
        editor.set_info(message);
    }
    Ok(())
}

/// `:new` and `:vnew`: a new window with a new empty buffer.
fn new(editor: &mut Editor, dir: Dir) -> Result<(), String> {
    let doc = editor.new_scratch_doc();
    editor.split(dir, Some(doc));
    Ok(())
}

fn close(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    if editor.close_focused() {
        Ok(())
    } else {
        Err("E444: Cannot close last window".to_string())
    }
}

fn only(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    editor.only();
    Ok(())
}
