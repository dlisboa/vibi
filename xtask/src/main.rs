//! Developer tasks for vibi. Run them with `cargo xtask <task>`.
//!
//! The `xtask` pattern keeps build scripts in Rust, so the project needs no
//! Makefile and no shell scripts. Each task is one module.
//!
//! | Task | What it does |
//! |---|---|
//! | `check` | fmt, clippy, tests, doc references, generated docs up to date |
//! | `docs` | regenerate `docs/reference/` |
//! | `shot <script.keys> [--out DIR]` | run a script in a pty, write SVG and PNG pictures |
//! | `gallery` | run every `shots/*.keys` into `docs/screenshots/` |
//! | `bench` | binary size, start-up time, memory for a 10 MB file |
//! | `graph [--out DIR]` | pictures and JSON of the module, type and call graphs |
//! | `install` | `cargo install --path .` |

mod bench;
mod check;
mod docs;
mod graph;
mod shot;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("check") => check::run(),
        Some("docs") => docs::write_all(),
        Some("shot") => shot::run(&args[1..]),
        Some("gallery") => shot::gallery(),
        Some("bench") => bench::run(),
        Some("graph") => graph::run(&args[1..]),
        Some("install") => cargo(&["install", "--path", "."]),
        _ => Err("usage: cargo xtask <check|docs|shot|gallery|bench|graph|install>".to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("xtask: {message}");
            ExitCode::FAILURE
        }
    }
}

/// The workspace root.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask is in the workspace")
        .to_path_buf()
}

/// The `HOME` of each vibi that xtask starts in a pty. That editor writes
/// the list of recent files, and the list of the user must not change.
fn pty_home() -> String {
    root().join("target/xtask-home").display().to_string()
}

/// Build the release binary of vibi. Return its path.
fn build_release() -> Result<PathBuf, String> {
    cargo(&["build", "--release", "--quiet", "-p", "vibi"])?;
    Ok(root().join("target/release/vibi"))
}

/// Run one `cargo` command in the workspace root. A non-zero exit status
/// is an error.
fn cargo(args: &[&str]) -> Result<(), String> {
    let status = Command::new(env!("CARGO"))
        .args(args)
        .current_dir(root())
        .status()
        .map_err(|e| format!("cannot start cargo: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`cargo {}` failed", args.join(" ")))
    }
}
