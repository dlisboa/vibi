//! Ex commands for files and quitting: `:w :q :wq :x :e :qa`.

use std::path::PathBuf;

use super::{ExArgs, ExCommand};
use crate::commands::format::{format_buffer, formatter_for};
use crate::editor::{Editor, ExRequest};

/// The message for a quit with unsaved changes.
const E37: &str = "E37: No write since last change (add ! to override)";

/// The commands of this module, in match order.
pub static COMMANDS: [ExCommand; 7] = [
    ExCommand {
        name: "write",
        abbrev: "w",
        aliases: &[],
        doc: "Write the buffer to its file, or to the given file",
        bang: true,
        takes_args: true,
        run: write,
    },
    ExCommand {
        name: "wq",
        abbrev: "wq",
        aliases: &["write-quit"],
        doc: "Write the buffer, then quit",
        bang: true,
        takes_args: true,
        run: write_quit,
    },
    ExCommand {
        name: "xit",
        abbrev: "x",
        aliases: &["exit", "write-quit-if-modified"],
        doc: "Write the buffer if it is modified, then quit",
        bang: true,
        takes_args: true,
        run: xit,
    },
    ExCommand {
        name: "quit",
        abbrev: "q",
        aliases: &[],
        doc: "Quit; refuse if the buffer has unsaved changes, unless !",
        bang: true,
        takes_args: false,
        run: quit,
    },
    ExCommand {
        name: "qall",
        abbrev: "qa",
        aliases: &["quit-all"],
        doc: "Quit; refuse if any buffer has unsaved changes, unless !",
        bang: true,
        takes_args: false,
        run: quit_all,
    },
    ExCommand {
        name: "edit",
        abbrev: "e",
        aliases: &["open"],
        doc: "Open a file; without a file, reload the current file",
        bang: true,
        takes_args: true,
        run: edit,
    },
    ExCommand {
        name: "enew",
        abbrev: "ene",
        aliases: &[],
        doc: "Edit a new empty buffer, with a file name if given",
        bang: false,
        takes_args: true,
        run: enew,
    },
];

fn write(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    write_command(editor, args, false)
}

fn write_quit(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    write_command(editor, args, true)
}

fn xit(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    if editor.current().1.is_modified() || !args.args.is_empty() {
        write_command(editor, args, true)
    } else {
        quit_window(editor, true)
    }
}

/// Write the focused buffer, running format-on-save unless `args.bang` is
/// set. When LSP formatting is needed, push `ExRequest::FormatAndSave` and
/// let the app finish the save (and optional quit) on reply.
fn write_command(editor: &mut Editor, args: &ExArgs, quit: bool) -> Result<(), String> {
    let path = (!args.args.is_empty()).then(|| expand_path(&args.args));
    let target = editor.current().1.check_save(path.as_deref(), args.bang)?;
    let mut format_error = None;
    if !args.bang && editor.current().1.modifiable {
        let spec = editor
            .current()
            .1
            .language_for_path(Some(&target))
            .and_then(|l| formatter_for(&editor.config.formatters, l))
            .cloned();
        if let Some(spec) = spec {
            if spec.should_auto_format(editor.config.options.auto_format) {
                format_error = format_buffer(editor, &spec, Some(&target)).err();
            }
        } else if editor.config.options.auto_format && editor.current().1.lsp.is_some() {
            editor
                .ex_requests
                .push(ExRequest::FormatAndSave { path, quit });
            return Ok(());
        }
    }
    let use_ec = editor.config.options.editorconfig;
    let (view, doc) = editor.current_mut();
    let message =
        doc.save_with_options(path.as_deref(), args.bang, use_ec, Some(&mut view.cursors))?;
    match format_error {
        Some(err) => editor.set_error(format!("{err} ({message})")),
        None => editor.set_info(message),
    }
    if quit {
        return quit_window(editor, true);
    }
    Ok(())
}

/// Close the focused window or quit after a deferred save completes.
///
/// # Errors
///
/// Never returns an error when forced, matching `:wq`.
pub fn quit_after_write(editor: &mut Editor) -> Result<(), String> {
    quit_window(editor, true)
}

fn quit(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    quit_window(editor, args.bang)
}

/// Close the focused window, or quit if it is the last one. Quitting
/// refuses while any buffer has unsaved changes, unless `force`.
fn quit_window(editor: &mut Editor, force: bool) -> Result<(), String> {
    if editor.close_focused() {
        return Ok(());
    }
    if editor.any_modified() && !force {
        return Err(E37.to_string());
    }
    editor.should_quit = true;
    Ok(())
}

fn quit_all(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    if editor.any_modified() && !args.bang {
        return Err(E37.to_string());
    }
    editor.should_quit = true;
    Ok(())
}

/// `:e file` shows a file in the window; the old buffer stays loaded, as
/// in Neovim (`hidden` is on). `:e` alone reloads the current file: it
/// refuses to drop unsaved changes, unless `!`.
fn edit(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    if args.args.is_empty() {
        if editor.current().1.is_modified() && !args.bang {
            return Err(E37.to_string());
        }
        let id = editor.current().1.id;
        let message = editor.reload(id)?;
        editor.set_info(message);
        return Ok(());
    }
    if args.args.trim() == "#" {
        return super::buffers::alternate(editor, args);
    }
    let message = editor.with_jump(|ed| ed.open_path(&expand_path(&args.args)))?;
    editor.set_info(message);
    Ok(())
}

/// `:enew [name]` shows a new empty buffer in the window. With a name the
/// buffer has that path, and `:w` creates the file. It refuses a name
/// that is open already or exists on disk: use `:e` for those.
fn enew(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let name = args.args.trim();
    if name.is_empty() {
        let doc = editor.new_scratch_doc();
        editor.with_jump(|ed| ed.show_doc(doc));
        editor.show_start_screen = false;
        return Ok(());
    }
    let path = expand_path(name);
    if path.exists()
        || editor
            .docs
            .values()
            .any(|d| d.path.as_deref() == Some(&path))
    {
        return Err(format!("E13: File exists: \"{name}\" (use :edit)"));
    }
    let message = editor.with_jump(|ed| ed.open_path(&path))?;
    editor.set_info(message);
    Ok(())
}

/// Expand a leading `~/` to the home directory.
pub fn expand_path(arg: &str) -> PathBuf {
    match (arg.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(arg),
    }
}
