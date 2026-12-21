//! Shell commands: `:!cmd`, `:r !cmd`, `:r file`, `:{range}!filter`, and
//! `:sh cmd`.
//!
//! Commands run with `$SHELL -c` (`/bin/zsh` if `SHELL` is not set). `expand`
//! replaces `%`, `{filename}`, `{filedir}` and `{filepath}` first.
//!
//! In the real terminal (`Editor::shell_interactive`), `:!cmd` needs the
//! terminal: it pushes an `ExRequest::Shell`, and the app suspends the
//! editor while the command runs. Without a terminal (tests, `--headless`),
//! `:!cmd` captures the output into the message line. Filters and
//! `:r !cmd` always capture: they read the output.
//!
//! `:sh cmd` never needs the terminal. It pushes an
//! `ExRequest::ShellPopup`, and the app runs the command in a background
//! job and shows the output in a popup (`ui::shell_output`).

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use super::{ExArgs, ExCommand};
use crate::core::changeset::ChangeSet;
use crate::core::cursor::Cursor;
use crate::core::position::{last_line, line_end_char};
use crate::editor::{Editor, ExRequest, root};

/// The commands of this module, in match order.
pub static COMMANDS: [ExCommand; 4] = [
    ExCommand {
        name: "!",
        abbrev: "!",
        aliases: &["shell-command"],
        doc: "Run a shell command; with a range, filter the lines through it",
        bang: false,
        takes_args: true,
        run: bang,
    },
    ExCommand {
        name: "read",
        abbrev: "r",
        aliases: &[],
        doc: "Insert a file, or the output of !cmd, below the cursor line",
        bang: false,
        takes_args: true,
        run: read,
    },
    ExCommand {
        name: "sh",
        abbrev: "sh",
        aliases: &[],
        doc: "Run a shell command; show its output in a popup",
        bang: false,
        takes_args: true,
        run: sh,
    },
    ExCommand {
        name: "suspend",
        abbrev: "sus",
        aliases: &["stop"],
        doc: "Suspend vibi and return to the parent shell",
        bang: false,
        takes_args: false,
        run: suspend,
    },
];

/// The output of a captured command.
struct Output {
    stdout: String,
    stderr: String,
    ok: bool,
}

/// The shell for commands.
pub fn shell_program() -> String {
    std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string())
}

/// The variables of a command: `{filename}` (the file name), `{filedir}`
/// (the directory) and `{filepath}` (the absolute path).
const FILE_VARS: [&str; 3] = ["filename", "filedir", "filepath"];

/// Shell-quote `text` in single quotes.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The value of a file variable for `path`, quoted, or `None` for a name
/// that is not a variable.
fn file_var(name: &str, path: &Path) -> Option<String> {
    let part = match name {
        "filepath" => Some(path),
        "filedir" => path.parent(),
        "filename" => path.file_name().map(Path::new),
        _ => return None,
    };
    Some(quote(&part.unwrap_or(Path::new("")).display().to_string()))
}

/// Expand the variables in a shell command:
///
/// - `%` and `{filepath}`: the absolute path of the current file;
/// - `{filedir}`: its directory, `{filename}`: its name with extension;
/// - `\%` and `\{`: a literal `%` or `{`.
///
/// Each value is shell-quoted, so the user does not quote it. `{` that
/// starts no variable name stays as it is (`{a,b}`, `${HOME}`). `%` with
/// no file is empty, as in vi; a `{...}` variable with no file is an
/// error, because `cp {filepath} dir` would run with a missing argument.
///
/// # Errors
///
/// `E499` if the command has a file variable and the buffer has no file.
pub fn expand(command: &str, editor: &Editor) -> Result<String, String> {
    let path = editor
        .current()
        .1
        .path
        .as_ref()
        .map(|p| root::absolute(p, &root::working_dir()));
    let mut out = String::new();
    let mut rest = command;
    while let Some(c) = rest.chars().next() {
        let next = rest[c.len_utf8()..].chars().next();
        if c == '\\' && matches!(next, Some('%' | '{')) {
            out.push(next.unwrap_or(c));
            rest = &rest[c.len_utf8() + 1..];
        } else if c == '%' {
            out.push_str(
                &path
                    .as_deref()
                    .map_or_else(String::new, |p| quote(&p.display().to_string())),
            );
            rest = &rest[1..];
        } else if let Some(name) = rest.strip_prefix('{').and_then(|r| {
            FILE_VARS
                .iter()
                .find(|v| r.starts_with(**v) && r[v.len()..].starts_with('}'))
        }) {
            let Some(path) = &path else {
                return Err(format!("E499: Empty file name for {{{name}}}"));
            };
            out.extend(file_var(name, path));
            rest = &rest[name.len() + 2..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    Ok(out)
}

/// Run `command` with `input` on stdin, and capture its output.
fn capture(command: &str, input: Option<&str>) -> Result<Output, String> {
    let mut child = Command::new(shell_program())
        .arg("-c")
        .arg(command)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("E282: Cannot run the shell: {e}"))?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        let _ = stdin.write_all(text.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    Ok(Output {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        ok: out.status.success(),
    })
}

/// `:!cmd` (run) or `:{range}!cmd` (filter).
fn bang(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let command = expand(&args.args, editor)?;
    if let Some(range) = args.range {
        return filter(editor, range.start, range.end, &command);
    }
    if editor.shell_interactive {
        editor.ex_requests.push(ExRequest::Shell { command });
        return Ok(());
    }
    let out = capture(&command, None)?;
    let text = if out.stdout.trim().is_empty() {
        out.stderr
    } else {
        out.stdout
    };
    editor.set_info(text.trim_end().to_string());
    Ok(())
}

/// Replace lines `first..=last` with the output of `command`, which gets
/// the lines on stdin. On failure, the buffer does not change.
fn filter(editor: &mut Editor, first: usize, last: usize, command: &str) -> Result<(), String> {
    let text = &editor.current().1.text;
    let start = text.line_to_char(first);
    let end = if last + 1 < text.len_lines() {
        text.line_to_char(last + 1)
    } else {
        text.len_chars()
    };
    let mut input = text.slice(start..end).to_string();
    let had_newline = input.ends_with('\n');
    if !had_newline {
        input.push('\n');
    }
    let out = capture(command, Some(&input))?;
    if !out.ok {
        let reason = if out.stderr.trim().is_empty() {
            "shell returned an error".to_string()
        } else {
            out.stderr.trim().to_string()
        };
        return Err(format!("E485: {reason}"));
    }
    let mut output = out.stdout;
    if !had_newline && output.ends_with('\n') {
        output.pop();
    }
    let (view, doc) = editor.current_mut();
    doc.apply(
        ChangeSet::replace(doc.text.len_chars(), start..end, &output),
        &mut view.cursors,
    );
    *view.cursors.primary_mut() = Cursor::at(crate::commands::first_non_blank_at(&doc.text, start));
    Ok(())
}

/// `:r file` or `:r !cmd`: insert below the range end (or the cursor line).
fn read(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let arg = args.args.trim();
    let content = match arg.strip_prefix('!') {
        Some(command) => {
            let command = expand(command, editor)?;
            let out = capture(&command, None)?;
            if !out.ok && out.stdout.is_empty() {
                return Err(format!("E485: {}", out.stderr.trim()));
            }
            out.stdout
        }
        None if arg.is_empty() => return Err("E32: No file name".to_string()),
        None => {
            std::fs::read_to_string(arg).map_err(|e| format!("E484: Can't open file {arg}: {e}"))?
        }
    };
    let line = args.lines(editor).end;
    insert_below(editor, line, &content);
    Ok(())
}

/// Insert `content` as lines below `line`. The cursor goes to the first
/// inserted line.
fn insert_below(editor: &mut Editor, line: usize, content: &str) {
    if content.is_empty() {
        return;
    }
    let (view, doc) = editor.current_mut();
    let text = &doc.text;
    let line = line.min(last_line(text));
    let eol = line_end_char(text, line);
    let body = content.strip_suffix('\n').unwrap_or(content);
    doc.apply(
        ChangeSet::insert(text.len_chars(), eol, &format!("\n{body}")),
        &mut view.cursors,
    );
    let pos = doc.text.line_to_char(line + 1);
    *view.cursors.primary_mut() = Cursor::at(crate::commands::first_non_blank_at(&doc.text, pos));
}

/// `:sh cmd`: run `cmd` in the background, and show its output in a popup.
fn sh(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    if args.args.trim().is_empty() {
        return Err("E471: Argument required".to_string());
    }
    let command = expand(args.args.trim(), editor)?;
    editor.ex_requests.push(ExRequest::ShellPopup { command });
    Ok(())
}

/// `:suspend` (`:sus`, `:stop`): suspend vibi and return to the parent shell.
#[expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]
fn suspend(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    editor.ex_requests.push(ExRequest::Suspend);
    Ok(())
}
