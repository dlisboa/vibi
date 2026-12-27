//! External CLI formatters: run a configured command on stdin and replace
//! buffer text with stdout as one undo step.
//!
//! If a language has multiple `FormatterSpec` entries, `formatter_for`
//! picks the first whose program is on `PATH`. If none is on `PATH`, it
//! returns the first matching spec so the user gets a clear error.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use crate::config::formatter::FormatterSpec;
use crate::core::changeset::ChangeSet;
use crate::core::cursor::{Cursor, Cursors};
use crate::core::line_ending;
use crate::core::position::clamp_normal;
use crate::editor::document::DocId;
use crate::editor::mode::Mode;
use crate::editor::{Editor, root};

/// The formatter spec for `language`: the first matching spec whose program
/// is on `PATH`, or the first matching spec if none is found.
pub fn formatter_for<'a>(specs: &'a [FormatterSpec], language: &str) -> Option<&'a FormatterSpec> {
    let mut first = None;
    for spec in specs.iter().filter(|s| s.handles(language)) {
        if first.is_none() {
            first = Some(spec);
        }
        if is_on_path(spec.program()) {
            return Some(spec);
        }
    }
    first
}

/// True if `program` is executable at its path or in a `PATH` directory.
pub fn is_on_path(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    if program.is_empty() {
        return false;
    }
    let is_exec = |p: &Path| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if program.contains('/') {
        return is_exec(Path::new(program));
    }
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .any(|p| is_exec(&p))
}

/// Format the whole focused document with `spec`. Return `Ok(true)` if the
/// text changed.
///
/// # Errors
///
/// Returns an error message if the formatter fails, is missing, or emits
/// invalid UTF-8. The buffer does not change on an error.
pub fn format_buffer(
    editor: &mut Editor,
    spec: &FormatterSpec,
    path_override: Option<&Path>,
) -> Result<bool, String> {
    let id = editor.current().1.id;
    format_doc(editor, id, spec, path_override)
}

/// Format document `doc_id` with `spec`. Return `Ok(true)` if the text
/// changed.
///
/// # Errors
///
/// Returns an error message if the formatter fails, is missing, or emits
/// invalid UTF-8. The document does not change on an error.
pub fn format_doc(
    editor: &mut Editor,
    doc_id: DocId,
    spec: &FormatterSpec,
    path_override: Option<&Path>,
) -> Result<bool, String> {
    let Some(doc) = editor.docs.get(&doc_id) else {
        return Ok(false);
    };
    let cwd = editor.root_of(doc);
    let file_path = path_override.or(doc.path.as_deref()).map(Path::to_path_buf);
    let old = doc.text.to_string();
    let new = run_external(spec, &old, &cwd, file_path.as_deref())?;
    let Some((start, end, replacement)) = minimal_replace(&old, &new) else {
        return Ok(false);
    };
    let len = editor.docs.get(&doc_id).map_or(0, |d| d.text.len_chars());
    let cs = ChangeSet::replace(len, start..end, replacement);
    apply_to_doc(editor, doc_id, cs);
    Ok(true)
}

/// Format the char range `start..end` of the focused document with `spec`.
/// Return `Ok(true)` if the text changed.
///
/// # Errors
///
/// Returns an error message if the formatter fails, is missing, or emits
/// invalid UTF-8. The buffer does not change on an error.
pub fn format_range(
    editor: &mut Editor,
    spec: &FormatterSpec,
    start: usize,
    end: usize,
) -> Result<bool, String> {
    let cwd = editor.project_root();
    let doc = editor.current().1;
    let file_path = doc.path.clone();
    let original = doc.text.slice(start..end).to_string();
    let had_newline = original.ends_with('\n');
    let mut input = original.clone();
    if !had_newline {
        input.push('\n');
    }
    let mut output = run_external(spec, &input, &cwd, file_path.as_deref())?;
    if !had_newline && output.ends_with('\n') {
        output.pop();
    }
    if output == original {
        return Ok(false);
    }
    let (view, doc) = editor.current_mut();
    let len = doc.text.len_chars();
    doc.apply(
        ChangeSet::replace(len, start..end, &output),
        &mut view.cursors,
    );
    let pos = crate::commands::first_non_blank_at(&doc.text, start);
    *view.cursors.primary_mut() = Cursor::at(pos);
    Ok(true)
}

/// Run `spec` with `input` on stdin in `cwd`, and return the LF-normalized
/// stdout.
///
/// # Errors
///
/// Returns an error if the command is empty, cannot spawn, exits non-zero,
/// or writes invalid UTF-8.
pub fn run_external(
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
    for var in ["filepath", "filedir", "filename"] {
        let token = format!("{{{var}}}");
        if !out.contains(&token) {
            continue;
        }
        let Some(path) = path else {
            return Err(format!("E499: Empty file name for {token}"));
        };
        let value = match var {
            "filepath" => path.display().to_string(),
            "filedir" => path.parent().unwrap_or(Path::new("")).display().to_string(),
            _ => path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        };
        out = out.replace(&token, &value);
    }
    Ok(out)
}

/// Minimal char-index range `(start, end, replacement)` that turns `old`
/// into `new`, or `None` if they are equal. Trimming the common prefix and
/// suffix keeps cursors and marks outside the changed text anchored.
fn minimal_replace<'a>(old: &str, new: &'a str) -> Option<(usize, usize, &'a str)> {
    let old_chars: Vec<char> = old.chars().collect();
    let new_chars: Vec<(usize, char)> = new.char_indices().collect();
    let prefix = old_chars
        .iter()
        .zip(new_chars.iter())
        .take_while(|(a, (_, b))| *a == b)
        .count();
    if prefix == old_chars.len() && prefix == new_chars.len() {
        return None;
    }
    let max_suffix = (old_chars.len() - prefix).min(new_chars.len() - prefix);
    let suffix = old_chars
        .iter()
        .rev()
        .zip(new_chars.iter().rev())
        .take(max_suffix)
        .take_while(|(a, (_, b))| *a == b)
        .count();
    let old_end = old_chars.len() - suffix;
    let new_end = new_chars.len() - suffix;
    let byte_start = new_chars.get(prefix).map_or(new.len(), |(i, _)| *i);
    let byte_end = new_chars.get(new_end).map_or(new.len(), |(i, _)| *i);
    Some((prefix, old_end, &new[byte_start..byte_end]))
}

/// Apply `cs` to `doc_id`, clamping cursors of the focused view.
fn apply_to_doc(editor: &mut Editor, doc_id: DocId, cs: ChangeSet) {
    let focused = editor.current().1.id == doc_id;
    if focused {
        let normal = !matches!(editor.mode, Mode::Insert);
        let (view, doc) = editor.current_mut();
        doc.apply(cs, &mut view.cursors);
        if normal {
            for cursor in view.cursors.iter_mut() {
                cursor.pos = clamp_normal(&doc.text, cursor.pos);
            }
        }
    } else if let Some(doc) = editor.docs.get_mut(&doc_id) {
        doc.apply(cs, &mut Cursors::single(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_replace_trims_common_ends() {
        assert_eq!(minimal_replace("abc", "abc"), None);
        assert_eq!(minimal_replace("abc", "abXc"), Some((2, 2, "X")));
        assert_eq!(minimal_replace("aaa", "aa"), Some((2, 3, "")));
        assert_eq!(minimal_replace("éa", "éb"), Some((1, 2, "b")));
    }
}
