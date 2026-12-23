//! Ex commands for windows: `:sp :vs :new :vnew :close :only`.

use std::path::PathBuf;

use super::{ExArgs, ExCommand};
use crate::editor::Editor;
use crate::editor::layout::Dir;

/// The commands of this module, in match order.
pub static COMMANDS: &[ExCommand] = &[
    ExCommand::new("split", "sp", split)
        .with_doc("Split the window, the new one below; with a file, show it there")
        .with_aliases(&["horizontal-split", "hsplit"])
        .with_args(),
    ExCommand::new("vsplit", "vs", vsplit)
        .with_doc("Split the window, the new one on the right; with a file, show it there")
        .with_aliases(&["vertical-split"])
        .with_args(),
    ExCommand::new("new", "new", new)
        .with_doc("Open a new window below with an empty buffer")
        .with_aliases(&["new-window"]),
    ExCommand::new("vnew", "vne", vnew)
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

fn split_with(editor: &mut Editor, dir: Dir, args: &ExArgs) -> Result<(), String> {
    editor.split(dir, None);
    if !args.args.is_empty() {
        let message = editor.open_path(&PathBuf::from(args.args.trim()))?;
        editor.set_info(message);
    }
    Ok(())
}

fn split(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    split_with(editor, Dir::Horizontal, args)
}

fn vsplit(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    split_with(editor, Dir::Vertical, args)
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]
fn new(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    let doc = editor.new_scratch_doc();
    editor.split(Dir::Horizontal, Some(doc));
    Ok(())
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]
fn vnew(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    let doc = editor.new_scratch_doc();
    editor.split(Dir::Vertical, Some(doc));
    Ok(())
}

fn close(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    if editor.close_focused() {
        Ok(())
    } else {
        Err("E444: Cannot close last window".to_string())
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]
fn only(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    editor.only();
    Ok(())
}
