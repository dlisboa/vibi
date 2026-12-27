//! Ex commands for files and quitting: `:w :q :wq :x :e :qa :recover`.

use std::path::PathBuf;

use super::{ExArgs, ExCommand};
use crate::commands::format::{format_doc, formatter_of};
use crate::editor::language::detect;
use crate::editor::save::SaveRequest;
use crate::editor::{Editor, ExRequest};

/// The message for a quit with unsaved changes.
const E37: &str = "E37: No write since last change (add ! to override)";

/// The commands of this module, in match order.
pub static COMMANDS: &[ExCommand] = &[
    ExCommand::new("write", "w", write)
        .with_doc("Write the buffer to its file, or to the given file")
        .with_bang()
        .with_args(),
    ExCommand::new("wq", "wq", write_quit)
        .with_doc("Write the buffer, then quit")
        .with_aliases(&["write-quit"])
        .with_bang()
        .with_args(),
    ExCommand::new("xit", "x", xit)
        .with_doc("Write the buffer if it is modified, then quit")
        .with_aliases(&["exit", "write-quit-if-modified"])
        .with_bang()
        .with_args(),
    ExCommand::new("quit", "q", quit)
        .with_doc("Quit; refuse if the buffer has unsaved changes, unless !")
        .with_bang(),
    ExCommand::new("qall", "qa", quit_all)
        .with_doc("Quit; refuse if any buffer has unsaved changes, unless !")
        .with_aliases(&["quit-all"])
        .with_bang(),
    ExCommand::new("edit", "e", edit)
        .with_doc("Open a file; without a file, reload the current file")
        .with_aliases(&["open"])
        .with_bang()
        .with_args(),
    ExCommand::new("enew", "ene", enew)
        .with_doc("Edit a new empty buffer, with a file name if given")
        .with_args(),
    ExCommand::new("recover", "rec", recover)
        .with_doc("Load the unsaved text from a crash; with !, delete it")
        .with_bang(),
];

fn write(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    write_command(editor, args, false)
}

/// Give the current buffer a language after a save gave it its first
/// path. A language that the buffer has already stays. A new language
/// runs `Editor::language_changed`, so a server can attach.
fn detect_language(editor: &mut Editor) {
    let doc = editor.current().1;
    if doc.language().is_some() {
        return;
    }
    let Some(path) = doc.path.as_deref() else {
        return;
    };
    let first = doc.text.line(0).to_string();
    let language = detect(&editor.config.filetypes, path, &first);
    editor.current_mut().1.set_language(language);
    if language.is_some() {
        editor.language_changed();
    }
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

/// Save the focused buffer. Format it first if auto-format is on, unless
/// the command has `!`. The language server formats asynchronously, so the
/// app ends that save (`ExRequest::FormatAndSave`).
fn write_command(editor: &mut Editor, args: &ExArgs, quit: bool) -> Result<(), String> {
    let doc = editor.current().1;
    let request = SaveRequest {
        doc: doc.id,
        path: (!args.args.is_empty()).then(|| expand_path(&args.args)),
        force: args.bang,
        quit,
    };
    let target = doc.check_save(request.path.as_deref(), request.force)?;
    let mut format_error = None;
    if !request.force && doc.modifiable {
        let auto_format = editor.config.options.auto_format;
        match formatter_of(editor, doc, Some(&target)) {
            Some(spec) if spec.should_auto_format(auto_format) => {
                format_error = format_doc(editor, request.doc, &spec, Some(&target)).err();
            }
            None if auto_format && editor.has_lsp() => {
                editor.ex_requests.push(ExRequest::FormatAndSave(request));
                return Ok(());
            }
            _ => {}
        }
    }
    finish_save(editor, &request, format_error.as_deref())
}

/// Save the document of `request` and show the result, with `format_error`
/// if its text could not be formatted. Then close the window if `request`
/// says so and the window still shows the document.
///
/// # Errors
///
/// Returns the message of `Editor::save_doc`. The window stays open then.
pub fn finish_save(
    editor: &mut Editor,
    request: &SaveRequest,
    format_error: Option<&str>,
) -> Result<(), String> {
    let doc = editor.docs.get(&request.doc);
    let had_path = doc.is_some_and(|d| d.path.is_some());
    let message = editor.save_doc(request.doc, request.path.as_deref(), request.force)?;
    let is_current = editor.current().1.id == request.doc;
    if is_current && !had_path {
        detect_language(editor);
    }
    match format_error {
        Some(error) => editor.set_error(format!("{error} ({message})")),
        None => editor.set_info(message),
    }
    if request.quit && is_current {
        return quit_window(editor, true);
    }
    Ok(())
}

fn quit(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    quit_window(editor, args.bang)
}

/// Close the focused window, or quit if it is the last one.
fn quit_window(editor: &mut Editor, force: bool) -> Result<(), String> {
    if editor.close_focused() {
        return Ok(());
    }
    quit_editor(editor, force)
}

fn quit_all(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    quit_editor(editor, args.bang)
}

/// Quit vibi. Refuse while any buffer has unsaved changes, unless `force`.
pub(super) fn quit_editor(editor: &mut Editor, force: bool) -> Result<(), String> {
    if editor.any_modified() && !force {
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

/// `:recover` loads the text that the panic hook saved for this file.
/// `:recover!` deletes it (`editor::recovery`).
fn recover(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let message = if args.bang {
        editor.discard_recovery()?
    } else if editor.check_modifiable() {
        editor.recover()?
    } else {
        return Ok(());
    };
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
