//! Buffer commands: `:ls :b :bn :bp :bd`, `:wa :wqa :xa`, `:cd :pwd`,
//! `:filepath`.
//!
//! A buffer is a `Document`. Buffer numbers are `DocId`s: 1, 2, 3 …, in
//! the order the buffers were opened. Buffers stay loaded when no window
//! shows them (`hidden` is always on, as in Neovim).

use std::path::PathBuf;

use super::{ExArgs, ExCommand};
use crate::editor::Editor;
use crate::editor::document::DocId;
use crate::editor::root::absolute;

/// The commands of this module, in match order.
pub static COMMANDS: [ExCommand; 12] = [
    ExCommand {
        name: "ls",
        abbrev: "ls",
        aliases: &["buffers", "buffer-list", "files"],
        doc: "List the buffers",
        bang: true,
        takes_args: false,
        run: list,
    },
    ExCommand {
        name: "bnext",
        abbrev: "bn",
        aliases: &["buffer-next"],
        doc: "Show the next buffer",
        bang: true,
        takes_args: false,
        run: next,
    },
    ExCommand {
        name: "bprevious",
        abbrev: "bp",
        aliases: &["bNext", "buffer-previous"],
        doc: "Show the previous buffer",
        bang: true,
        takes_args: false,
        run: previous,
    },
    ExCommand {
        name: "bdelete",
        abbrev: "bd",
        aliases: &["buffer-close"],
        doc: "Delete a buffer (the current one, or N); refuse with unsaved changes unless !",
        bang: true,
        takes_args: true,
        run: delete,
    },
    ExCommand {
        name: "bwipeout",
        abbrev: "bw",
        aliases: &["buffer-wipe"],
        doc: "Wipe out a buffer: the same as :bdelete",
        bang: true,
        takes_args: true,
        run: delete,
    },
    ExCommand {
        name: "buffer",
        abbrev: "b",
        aliases: &[],
        doc: "Show buffer N, or the buffer whose name contains the text",
        bang: true,
        takes_args: true,
        run: buffer,
    },
    ExCommand {
        name: "wall",
        abbrev: "wa",
        aliases: &["write-all"],
        doc: "Write all modified buffers",
        bang: true,
        takes_args: false,
        run: write_all,
    },
    ExCommand {
        name: "wqall",
        abbrev: "wqa",
        aliases: &["xall", "xa", "write-quit-all"],
        doc: "Write all modified buffers, then quit",
        bang: true,
        takes_args: false,
        run: write_quit_all,
    },
    ExCommand {
        name: "cd",
        abbrev: "cd",
        aliases: &["change-current-directory"],
        doc: "Change the working directory",
        bang: false,
        takes_args: true,
        run: cd,
    },
    ExCommand {
        name: "pwd",
        abbrev: "pw",
        aliases: &["show-directory"],
        doc: "Show the working directory",
        bang: false,
        takes_args: false,
        run: pwd,
    },
    ExCommand {
        name: "filepath",
        abbrev: "filepath",
        aliases: &["path"],
        doc: "Show the absolute path of the file of the buffer",
        bang: false,
        takes_args: false,
        run: filepath,
    },
    ExCommand {
        name: "balt",
        abbrev: "balt",
        aliases: &["buffer-alternate"],
        doc: "Show the alternate buffer (as :e# and <C-^>)",
        bang: false,
        takes_args: false,
        run: alternate,
    },
];

/// `:ls`: one line per buffer: `  2 %a + "name" line 3`. `%` is the
/// current buffer, `#` the alternate, `a` shown in a window, `h` hidden,
/// `+` modified.
#[expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]
fn list(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    let current = editor.current().1.id;
    let lines: Vec<String> = editor
        .docs
        .values()
        .map(|doc| {
            let shown = editor.views.values().find(|v| v.doc == doc.id);
            let mark = if doc.id == current {
                '%'
            } else if editor.alternate == Some(doc.id) {
                '#'
            } else {
                ' '
            };
            let state = if shown.is_some() { 'a' } else { 'h' };
            let modified = if doc.is_modified() { '+' } else { ' ' };
            let pos = shown
                .map_or(0, |v| v.cursors.primary().pos)
                .min(doc.text.len_chars());
            let line = doc.text.char_to_line(pos) + 1;
            format!(
                "{:>3} {mark}{state} {modified} \"{}\" line {line}",
                doc.id.0,
                doc.display_name()
            )
        })
        .collect();
    editor.set_info(lines.join("\n"));
    Ok(())
}

/// The buffer ids, in order.
fn ids(editor: &Editor) -> Vec<DocId> {
    editor.docs.keys().copied().collect()
}

/// Show the buffer `steps` after (or before) the current one.
fn cycle(editor: &mut Editor, forward: bool) {
    let ids = ids(editor);
    let current = editor.current().1.id;
    let at = ids.iter().position(|id| *id == current).unwrap_or(0);
    let n = ids.len();
    let next = if forward {
        (at + 1) % n
    } else {
        (at + n - 1) % n
    };
    editor.with_jump(|ed| ed.show_doc(ids[next]));
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]
fn next(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    cycle(editor, true);
    Ok(())
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]
fn previous(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    cycle(editor, false);
    Ok(())
}

/// The buffer that `arg` names: a number, or the only buffer whose name
/// contains the text.
fn find_buffer(editor: &Editor, arg: &str) -> Result<DocId, String> {
    if let Ok(n) = arg.parse::<u32>() {
        return editor
            .docs
            .contains_key(&DocId(n))
            .then_some(DocId(n))
            .ok_or(format!("E86: Buffer {n} does not exist"));
    }
    let matches: Vec<DocId> = editor
        .docs
        .values()
        .filter(|d| {
            d.path
                .as_ref()
                .is_some_and(|p| p.display().to_string().contains(arg))
        })
        .map(|d| d.id)
        .collect();
    match matches.as_slice() {
        [one] => Ok(*one),
        [] => Err(format!("E94: No matching buffer for {arg}")),
        _ => Err(format!("E93: More than one match for {arg}")),
    }
}

fn buffer(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let arg = args.args.trim();
    if arg.is_empty() {
        return Ok(());
    }
    let id = find_buffer(editor, arg)?;
    editor.with_jump(|ed| ed.show_doc(id));
    Ok(())
}

fn delete(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let arg = args.args.trim();
    let id = if arg.is_empty() {
        editor.current().1.id
    } else {
        find_buffer(editor, arg)?
    };
    let modified = editor
        .docs
        .get(&id)
        .is_some_and(crate::editor::document::Document::is_modified);
    if modified && !args.bang {
        return Err(format!(
            "E89: No write since last change for buffer {} (add ! to override)",
            id.0
        ));
    }
    editor.delete_doc(id);
    Ok(())
}

/// Write each modified buffer that has a file. When `force` is false, run
/// any configured external formatter whose auto-format is active before
/// saving. Return the errors.
fn write_modified(editor: &mut Editor, force: bool) -> Result<usize, String> {
    let ids: Vec<DocId> = editor
        .docs
        .values()
        .filter(|d| d.is_modified() && d.path.is_some())
        .map(|d| d.id)
        .collect();
    let use_ec = editor.config.options.editorconfig;
    let focus_view = editor.focus;
    let focus_doc = editor.views.get(&focus_view).map(|v| v.doc);
    let mut written = 0;
    let mut errors = Vec::new();
    for id in ids {
        if !force && let Err(e) = format_before_write_all(editor, id) {
            errors.push(e);
        }
        let Some(doc) = editor.docs.get_mut(&id) else {
            continue;
        };
        let cursors = (focus_doc == Some(id))
            .then(|| editor.views.get_mut(&focus_view).map(|v| &mut v.cursors))
            .flatten();
        match doc.save_with_options(None, force, use_ec, cursors) {
            Ok(_) => written += 1,
            Err(e) => errors.push(e),
        }
    }
    if errors.is_empty() {
        Ok(written)
    } else {
        Err(errors.join("; "))
    }
}

/// Run the external formatter for document `id` if configured and auto-format
/// is enabled for it.
fn format_before_write_all(editor: &mut Editor, id: DocId) -> Result<(), String> {
    let spec = editor
        .docs
        .get(&id)
        .filter(|d| d.modifiable)
        .and_then(crate::editor::document::Document::language)
        .and_then(|l| crate::commands::format::formatter_for(&editor.config.formatters, l))
        .filter(|s| s.should_auto_format(editor.config.options.auto_format))
        .cloned();
    if let Some(spec) = spec {
        crate::commands::format::format_doc(editor, id, &spec, None)?;
    }
    Ok(())
}

fn write_all(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let written = write_modified(editor, args.bang)?;
    editor.set_info(format!("{written} buffers written"));
    Ok(())
}

fn write_quit_all(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    write_modified(editor, args.bang)?;
    if editor.any_modified() && !args.bang {
        return Err("E37: No write since last change (add ! to override)".to_string());
    }
    editor.should_quit = true;
    Ok(())
}

fn cd(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let target = match args.args.trim() {
        "" => PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/".to_string())),
        arg => PathBuf::from(arg),
    };
    std::env::set_current_dir(&target)
        .map_err(|e| format!("E344: Can't find directory {}: {e}", target.display()))?;
    pwd(editor, args)
}

fn pwd(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    editor.set_info(cwd.display().to_string());
    Ok(())
}

/// `:filepath`: the path of the current buffer, made absolute from the
/// working directory, with `.` and `..` removed. The file system is not
/// read, so a file that is not written yet also has a path. `:w` writes
/// to this path.
fn filepath(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    let path = editor.current().1.path.clone().ok_or("E32: No file name")?;
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    editor.set_info(absolute(&path, &cwd).display().to_string());
    Ok(())
}

/// `:e#`, `<C-^>`: the alternate buffer.
///
/// # Errors
///
/// Returns `E23` if there is no alternate buffer.
pub fn alternate(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    let id = editor
        .alternate
        .filter(|id| editor.docs.contains_key(id))
        .ok_or("E23: No alternate file")?;
    editor.with_jump(|ed| ed.show_doc(id));
    Ok(())
}
