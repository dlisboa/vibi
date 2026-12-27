//! External CLI formatters: run a configured command on stdin and replace
//! buffer text with stdout as one undo step.
//!
//! If a language has several `FormatterSpec`s, `formatter_of` picks the
//! first whose program is on `PATH`. If none is, it picks the first, so the
//! user gets an error with the name of the program.

use std::io::Write;
use std::ops::Range;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use crate::commands::ex::shell::{FILE_VARS, file_var};
use crate::commands::first_non_blank_at;
use crate::config::formatter::FormatterSpec;
use crate::core::changeset::Edit;
use crate::core::cursor::Cursor;
use crate::core::line_ending;
use crate::editor::document::{DocId, Document};
use crate::editor::{Editor, root};
use crate::program::find_program;

/// The formatter for the text of `doc` in the file `target`, or in its own
/// file. See the module doc.
pub fn formatter_of(
    editor: &Editor,
    doc: &Document,
    target: Option<&Path>,
) -> Option<FormatterSpec> {
    let config = &editor.config;
    let language = match target {
        Some(path) => doc.language_for_path(&config.filetypes, path),
        None => doc.language(),
    }?;
    let mut specs = config.formatters.iter().filter(|s| s.handles(language));
    let first = specs.clone().next();
    specs
        .find(|s| find_program(s.program()).is_some())
        .or(first)
        .cloned()
}

/// Format the text of document `id` with `spec`. `target` replaces the
/// path of the document in the arguments.
///
/// # Errors
///
/// Returns an error message if the formatter fails, is missing, or emits
/// invalid UTF-8. The document does not change on an error.
pub fn format_doc(
    editor: &mut Editor,
    id: DocId,
    spec: &FormatterSpec,
    target: Option<&Path>,
) -> Result<(), String> {
    let Some(doc) = editor.docs.get(&id) else {
        return Ok(());
    };
    let old = doc.text.to_string();
    let path = target.or(doc.path.as_deref());
    let new = run_external(spec, &old, &editor.root_of(doc), path)?;
    editor.apply_edits(id, Vec::from_iter(minimal_edit(&old, &new)));
    Ok(())
}

/// Format the chars in `range` of the focused document with `spec`.
///
/// # Errors
///
/// Returns an error message if the formatter fails, is missing, or emits
/// invalid UTF-8. The buffer does not change on an error.
pub fn format_range(
    editor: &mut Editor,
    spec: &FormatterSpec,
    range: Range<usize>,
) -> Result<(), String> {
    let doc = editor.current().1;
    let mut old = doc.text.slice(range.clone()).to_string();
    let add_newline = !old.ends_with('\n');
    if add_newline {
        old.push('\n');
    }
    let mut new = run_external(spec, &old, &editor.root_of(doc), doc.path.as_deref())?;
    if add_newline {
        old.pop();
        if new.ends_with('\n') {
            new.pop();
        }
    }
    if new == old {
        return Ok(());
    }
    let (view, doc) = editor.current_mut();
    let start = range.start;
    doc.apply_edits([Edit::replace(range, new)], &mut view.cursors);
    *view.cursors.primary_mut() = Cursor::at(first_non_blank_at(&doc.text, start));
    Ok(())
}

/// Run `spec` with `input` on stdin in `cwd`, and return the LF-normalized
/// stdout.
fn run_external(
    spec: &FormatterSpec,
    input: &str,
    cwd: &Path,
    file_path: Option<&Path>,
) -> Result<String, String> {
    let Some((program, raw_args)) = spec.command.split_first() else {
        return Err("Formatter command is empty".to_string());
    };
    let args = expand_args(raw_args, file_path)?;
    let output = spawn_and_pipe(program, &args, input, cwd)?;
    check_output(program, output)
}

/// Spawn `program` with `args`, write `input` on a scoped thread to avoid
/// pipe deadlocks, and wait for its output.
fn spawn_and_pipe(
    program: &str,
    args: &[String],
    input: &str,
    cwd: &Path,
) -> Result<Output, String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if cwd.is_dir() {
        cmd.current_dir(cwd);
    }
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("Formatter not found: {program}")
        } else {
            format!("Cannot run formatter {program}: {e}")
        }
    })?;
    let stdin = child.stdin.take();
    std::thread::scope(|s| {
        if let Some(mut stdin) = stdin {
            s.spawn(move || {
                let _ = stdin.write_all(input.as_bytes());
            });
        }
        child.wait_with_output()
    })
    .map_err(|e| format!("Formatter {program} failed: {e}"))
}

/// Validate exit status and UTF-8 output, and normalize line endings to LF.
fn check_output(program: &str, output: Output) -> Result<String, String> {
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        let reason = if detail.is_empty() {
            format!("exited with {}", output.status)
        } else {
            detail.to_string()
        };
        return Err(format!("Formatter {program} failed: {reason}"));
    }
    let stdout = String::from_utf8(output.stdout)
        .map_err(|_| format!("Formatter {program} returned invalid UTF-8"))?;
    Ok(line_ending::normalize_to_lf(stdout))
}

/// Expand `{filepath}`, `{filedir}` and `{filename}` placeholders in args.
fn expand_args(args: &[String], file_path: Option<&Path>) -> Result<Vec<String>, String> {
    let abs = file_path.map(|p| root::absolute(p, &root::working_dir()));
    args.iter()
        .map(|arg| expand_arg(arg, abs.as_deref()))
        .collect()
}

fn expand_arg(arg: &str, path: Option<&Path>) -> Result<String, String> {
    let mut out = arg.to_string();
    for var in FILE_VARS {
        let token = format!("{{{var}}}");
        if out.contains(&token) {
            let path = path.ok_or_else(|| format!("E499: Empty file name for {token}"))?;
            out = out.replace(&token, &file_var(var, path).unwrap_or_default());
        }
    }
    Ok(out)
}

/// The edit that turns `old` into `new`, or `None` if they are equal. It
/// leaves out the common prefix and suffix, so cursors and marks outside
/// the changed text keep their place.
fn minimal_edit(old: &str, new: &str) -> Option<Edit> {
    if old == new {
        return None;
    }
    let prefix = common_len(old.chars(), new.chars());
    let (old_rest, new_rest) = (&old[prefix..], &new[prefix..]);
    let suffix = common_len(old_rest.chars().rev(), new_rest.chars().rev());
    let start = old[..prefix].chars().count();
    let deleted = &old_rest[..old_rest.len() - suffix];
    let inserted = &new_rest[..new_rest.len() - suffix];
    Some(Edit::replace(
        start..start + deleted.chars().count(),
        inserted,
    ))
}

/// The length in bytes of the chars that `a` and `b` both start with.
fn common_len(a: impl Iterator<Item = char>, b: impl Iterator<Item = char>) -> usize {
    a.zip(b)
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_edit_trims_common_ends() {
        assert_eq!(minimal_edit("abc", "abc"), None);
        assert_eq!(minimal_edit("abc", "abXc"), Some(Edit::insert(2, "X")));
        assert_eq!(minimal_edit("aaa", "aa"), Some(Edit::replace(2..3, "")));
        assert_eq!(minimal_edit("éa", "éb"), Some(Edit::replace(1..2, "b")));
        assert_eq!(minimal_edit("aéz", "aüz"), Some(Edit::replace(1..2, "ü")));
        assert_eq!(minimal_edit("", "é"), Some(Edit::insert(0, "é")));
    }
}
