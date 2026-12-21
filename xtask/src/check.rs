//! `cargo xtask check`: everything that must pass before a commit.
//!
//! 1. `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`.
//! 2. Each `` `src/…/file.rs:function` `` reference in `docs/` names a
//!    function that exists, so the walkthroughs cannot go stale.
//! 3. `docs/reference/` is equal to what `cargo xtask docs` generates.
//! 4. Functions longer than 40 lines are listed as warnings.

use std::fs;
use std::path::Path;

use crate::{cargo, docs, root};

/// Run all checks. Stop at the first failure.
pub fn run() -> Result<(), String> {
    cargo(&["fmt", "--all", "--check"])?;
    cargo(&[
        "clippy",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ])?;
    cargo(&[
        "clippy",
        "--workspace",
        "--all-targets",
        "--features",
        "static-grammars",
        "--",
        "-D",
        "warnings",
    ])?;
    cargo(&[
        "test",
        "--workspace",
        "--features",
        "static-grammars",
        "--quiet",
    ])?;
    cargo(&["test", "--workspace", "--quiet"])?;
    check_doc_references()?;
    docs::check_up_to_date()?;
    warn_long_functions();
    println!("xtask check: all checks passed");
    Ok(())
}

/// Check every `` `src/x.rs:name` `` reference in the Markdown files under `docs/`.
fn check_doc_references() -> Result<(), String> {
    let mut missing = Vec::new();
    for md in markdown_files(&root().join("docs")) {
        let text = fs::read_to_string(&md).map_err(|e| e.to_string())?;
        for (file, function) in references(&text) {
            let source = fs::read_to_string(root().join(&file)).unwrap_or_default();
            if !defines(&source, &function) {
                missing.push(format!("{}: `{file}:{function}`", md.display()));
            }
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("stale doc references:\n{}", missing.join("\n")))
    }
}

/// The `(file, function)` pairs in `` `src/….rs:name` `` references.
fn references(text: &str) -> Vec<(String, String)> {
    text.split('`')
        .filter_map(|part| {
            let (file, function) = part.split_once(".rs:")?;
            let function_ok =
                !function.is_empty() && function.chars().all(|c| c.is_alphanumeric() || c == '_');
            (file.starts_with("src/") && function_ok)
                .then(|| (format!("{file}.rs"), function.to_string()))
        })
        .collect()
}

/// True if `source` has `fn name` followed by `(` or `<`.
fn defines(source: &str, name: &str) -> bool {
    let needle = format!("fn {name}");
    source
        .match_indices(&needle)
        .any(|(i, _)| matches!(source[i + needle.len()..].chars().next(), Some('(' | '<')))
}

fn markdown_files(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && !path.ends_with("superpowers") {
            out.extend(markdown_files(&path));
        } else if path.extension().is_some_and(|e| e == "md") {
            out.push(path);
        }
    }
    out
}

/// Print the non-test functions in `src/` that have more than 40 lines.
fn warn_long_functions() {
    for file in rust_files(&root().join("src")) {
        let text = fs::read_to_string(&file).unwrap_or_default();
        let body = text.split("#[cfg(test)]").next().unwrap_or("");
        for (name, lines) in long_functions(body, 40) {
            println!(
                "warning: {}: fn {name} has {lines} lines",
                file.strip_prefix(root()).unwrap_or(&file).display()
            );
        }
    }
}

/// Functions with more than `limit` lines. A function ends at the first
/// line that is its own indent followed by `}`.
fn long_functions(text: &str, limit: usize) -> Vec<(String, usize)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let Some(rest) = trimmed
            .strip_prefix("pub fn ")
            .or_else(|| trimmed.strip_prefix("fn "))
        else {
            continue;
        };
        let is_declaration = lines[i..]
            .iter()
            .find(|l| l.contains('{') || l.trim_end().ends_with(';'))
            .is_none_or(|l| !l.contains('{'));
        if is_declaration {
            continue;
        }
        let indent = &line[..line.len() - trimmed.len()];
        let close = format!("{indent}}}");
        if let Some(len) = lines[i + 1..].iter().position(|l| *l == close)
            && len + 2 > limit
        {
            let name = rest.split(['(', '<']).next().unwrap_or(rest).to_string();
            out.push((name, len + 2));
        }
    }
    out
}

fn rust_files(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(rust_files(&path));
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    out
}
