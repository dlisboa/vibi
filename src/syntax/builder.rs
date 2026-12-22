//! Build tree-sitter grammar packs into shared libraries (ADR 0015).
//!
//! Both `cargo xtask grammars` and `:grammar install` use this module so
//! packs always share one layout:
//!
//! ```text
//! <grammars_dir>/<name>/
//!     parser.dylib       # compiled with cc -O2 -shared -fPIC, stripped
//!     highlights.scm     # combined highlight queries for this grammar
//!     inline.dylib       # Markdown only
//!     inline.scm         # Markdown only
//! ```
//!
//! Each build stages into a temporary directory, atomically moves it into
//! place, and calls [`super::loader::warm_library`] so macOS checks the
//! ad-hoc signature during install instead of at editor startup.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use super::languages;
use super::loader;
use super::registry::{self, GrammarSpec};

/// Counter for unique temporary build directories within one process.
static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Where [`build_pack`] looks for grammar C sources.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceMode {
    /// Only Cargo's local registry cache (`$CARGO_HOME/registry/src`).
    CargoCache,
    /// Always fetch the pinned commit from upstream git.
    Git,
    /// Use Cargo's local registry cache when present, else fetch from git.
    Auto,
}

/// Summary returned after installing one grammar pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallReport {
    /// Pack name (e.g. `"rust"`).
    pub name: &'static str,
    /// ABI version reported by the warmed `parser.dylib`.
    pub abi: usize,
    /// Total bytes of `.dylib` files installed in the pack.
    pub bytes: u64,
}

/// Remove a staging or checkout directory when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(parent: &Path, prefix: &str) -> Result<Self, String> {
        fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(".tmp-{prefix}-{}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).map_err(|e| format!("cannot create {}: {e}", path.display()))?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A resolved source tree: either borrowed from Cargo's cache or a
/// temporary git checkout cleaned up on drop.
struct SourceTree {
    path: PathBuf,
    _temp: Option<TempDir>,
}

/// Build and install `spec` into `dest_dir/<spec.name>/`.
///
/// # Errors
///
/// Returns a message if fetching sources, compiling C code, reading queries
/// or warming the resulting library fails.
pub fn build_pack(
    spec: &'static GrammarSpec,
    dest_dir: &Path,
    mode: SourceMode,
) -> Result<InstallReport, String> {
    let main = resolve_source(spec, dest_dir, mode)?;
    let mut extras: Vec<(&str, SourceTree)> = Vec::new();
    for extra in spec.extra_queries {
        if extras.iter().any(|(name, _)| *name == extra.pack) {
            continue;
        }
        let dep = registry::find(extra.pack)
            .ok_or_else(|| format!("unknown dependency grammar `{}`", extra.pack))?;
        extras.push((extra.pack, resolve_source(dep, dest_dir, mode)?));
    }
    let extra_refs: Vec<(&str, &Path)> = extras
        .iter()
        .map(|(name, tree)| (*name, tree.path.as_path()))
        .collect();
    build_pack_from_dir(spec, &main.path, &extra_refs, dest_dir)
}

/// Build and install `spec` from already-available local source directories.
///
/// # Errors
///
/// Returns a message if compiling, writing queries or warming fails.
pub fn build_pack_from_dir(
    spec: &'static GrammarSpec,
    source_root: &Path,
    extra_roots: &[(&str, &Path)],
    dest_dir: &Path,
) -> Result<InstallReport, String> {
    let stage = TempDir::new(dest_dir, spec.name)?;
    let main_src = sub_src_dir(source_root, spec.subdir);
    let main_dylib = stage.path().join("parser.dylib");
    compile_parser(&main_src, &main_dylib)?;
    let mut bytes = file_len(&main_dylib)?;
    let highlights = assemble_highlights(spec, source_root, extra_roots)?;
    fs::write(stage.path().join("highlights.scm"), highlights)
        .map_err(|e| format!("cannot write highlights.scm: {e}"))?;
    if let Some(inline) = spec.inline {
        let inline_src = sub_src_dir(source_root, inline.subdir);
        let inline_dylib = stage.path().join("inline.dylib");
        compile_parser(&inline_src, &inline_dylib)?;
        bytes += file_len(&inline_dylib)?;
        let query = read_query(source_root, inline.query)?;
        fs::write(stage.path().join("inline.scm"), query)
            .map_err(|e| format!("cannot write inline.scm: {e}"))?;
    }
    let final_dir = install_atomic(stage.path(), &dest_dir.join(spec.name))?;
    let abi = warm_installed(spec, &final_dir)?;
    languages::evict(spec.name);
    Ok(InstallReport {
        name: spec.name,
        abi,
        bytes,
    })
}

/// Remove the installed pack `name` from `dest_dir`. Return true if a pack
/// existed and was removed.
///
/// # Errors
///
/// Returns a message if removing the directory fails.
pub fn remove_pack(name: &str, dest_dir: &Path) -> Result<bool, String> {
    let pack = dest_dir.join(name);
    if !pack.exists() {
        return Ok(false);
    }
    fs::remove_dir_all(&pack).map_err(|e| format!("cannot remove {}: {e}", pack.display()))?;
    languages::evict(name);
    Ok(true)
}

/// Resolve the source tree for `spec` according to `mode`.
fn resolve_source(
    spec: &GrammarSpec,
    work_parent: &Path,
    mode: SourceMode,
) -> Result<SourceTree, String> {
    if matches!(mode, SourceMode::CargoCache | SourceMode::Auto)
        && let Some(path) = find_in_cargo_cache(spec)
    {
        return Ok(SourceTree { path, _temp: None });
    }
    if mode == SourceMode::CargoCache {
        return Err(format!(
            "crate `{}` not found in Cargo registry cache; run `cargo fetch` or use `--git`",
            spec.crate_name
        ));
    }
    fetch_git(spec, work_parent)
}

/// Find a cached crate matching `spec.crate_name` under
/// `$CARGO_HOME/registry/src/*/`.
pub fn find_in_cargo_cache(spec: &GrammarSpec) -> Option<PathBuf> {
    let cargo_home = std::env::var_os("CARGO_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")))?;
    let src_root = cargo_home.join("registry/src");
    let prefix = format!("{}-", spec.crate_name);
    let mut matches = Vec::new();
    for index in fs::read_dir(src_root).ok()?.flatten() {
        let Ok(entries) = fs::read_dir(index.path()) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if is_crate_dir(name, &prefix)
                && sub_src_dir(&entry.path(), spec.subdir)
                    .join("parser.c")
                    .is_file()
            {
                matches.push(entry.path());
            }
        }
    }
    matches.sort();
    matches.pop()
}

/// True if `dir_name` is `<crate>-<digit>...`, avoiding prefix collisions
/// like `tree-sitter-dockerfile` vs `tree-sitter-dockerfile-updated`.
fn is_crate_dir(dir_name: &str, prefix: &str) -> bool {
    dir_name
        .strip_prefix(prefix)
        .and_then(|rest| rest.as_bytes().first())
        .is_some_and(u8::is_ascii_digit)
}

/// Shallow-fetch the pinned commit `spec.rev` from `spec.repo`.
fn fetch_git(spec: &GrammarSpec, work_parent: &Path) -> Result<SourceTree, String> {
    let temp = TempDir::new(work_parent, &format!("git-{}", spec.name))?;
    let dir = temp.path();
    run_cmd(
        Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(dir),
        "git init",
    )?;
    run_cmd(
        Command::new("git")
            .args(["fetch", "--quiet", "--depth", "1", spec.repo, spec.rev])
            .current_dir(dir),
        &format!("git fetch {}", spec.name),
    )?;
    run_cmd(
        Command::new("git")
            .args(["checkout", "--quiet", "FETCH_HEAD"])
            .current_dir(dir),
        &format!("git checkout {}", spec.name),
    )?;
    Ok(SourceTree {
        path: dir.to_path_buf(),
        _temp: Some(temp),
    })
}

/// Compile `src_dir/parser.c` (and optional `scanner.c`) into a stripped
/// shared library at `out_path`.
///
/// # Errors
///
/// Returns a message if `parser.c` is missing or if `cc` or `strip` fails.
pub fn compile_parser(src_dir: &Path, out_path: &Path) -> Result<(), String> {
    let parser = src_dir.join("parser.c");
    if !parser.is_file() {
        return Err(format!("missing {}", parser.display()));
    }
    let mut cmd = Command::new("cc");
    cmd.args([
        "-O2",
        "-std=c11",
        "-shared",
        "-fPIC",
        "-Wno-unused-value",
        "-Wno-unused-parameter",
        "-Wno-unused-but-set-variable",
        "-Wno-implicit-fallthrough",
        "-Wl,-x",
    ])
    .arg("-I")
    .arg(src_dir)
    .arg(&parser);
    let scanner = src_dir.join("scanner.c");
    if scanner.is_file() {
        cmd.arg(&scanner);
    }
    cmd.arg("-o").arg(out_path);
    run_cmd(&mut cmd, &format!("cc {}", out_path.display()))?;
    run_cmd(
        Command::new("strip").args(["-x"]).arg(out_path),
        &format!("strip {}", out_path.display()),
    )
}

/// Concatenate the highlight queries of `spec` and its `extra_queries`.
fn assemble_highlights(
    spec: &GrammarSpec,
    source_root: &Path,
    extra_roots: &[(&str, &Path)],
) -> Result<String, String> {
    let mut out = String::new();
    for rel in spec.queries {
        let raw = read_query(source_root, rel)?;
        let text = if spec.strip_ruby_catch_all {
            languages::strip_ruby_catch_all(&raw)
        } else {
            raw.as_str()
        };
        append_query(&mut out, text);
    }
    for extra in spec.extra_queries {
        let root = extra_roots
            .iter()
            .find_map(|(name, path)| (*name == extra.pack).then_some(*path))
            .ok_or_else(|| format!("missing source tree for `{}`", extra.pack))?;
        let text = read_query(root, extra.path)?;
        append_query(&mut out, &text);
    }
    Ok(out)
}

fn append_query(out: &mut String, part: &str) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(part);
}

fn read_query(root: &Path, rel: &str) -> Result<String, String> {
    let path = root.join(rel);
    fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

fn sub_src_dir(root: &Path, subdir: &str) -> PathBuf {
    if subdir.is_empty() {
        root.join("src")
    } else {
        root.join(subdir).join("src")
    }
}

/// Move `stage` into `target`, replacing any previous installation.
fn install_atomic(stage: &Path, target: &Path) -> Result<PathBuf, String> {
    if target.exists() {
        fs::remove_dir_all(target)
            .map_err(|e| format!("cannot replace {}: {e}", target.display()))?;
    }
    fs::rename(stage, target).map_err(|e| {
        format!(
            "cannot move {} to {}: {e}",
            stage.display(),
            target.display()
        )
    })?;
    Ok(target.to_path_buf())
}

/// Warm every `.dylib` inside an installed pack so macOS caches its
/// ad-hoc code signature right now.
fn warm_installed(spec: &GrammarSpec, pack_dir: &Path) -> Result<usize, String> {
    let abi = loader::warm_library(spec.name, &pack_dir.join("parser.dylib"), spec.symbol)
        .map_err(|e| e.to_string())?;
    if let Some(inline) = spec.inline {
        loader::warm_library(spec.name, &pack_dir.join("inline.dylib"), inline.symbol)
            .map_err(|e| e.to_string())?;
    }
    Ok(abi)
}

fn file_len(path: &Path) -> Result<u64, String> {
    fs::metadata(path)
        .map(|m| m.len())
        .map_err(|e| format!("cannot stat {}: {e}", path.display()))
}

fn run_cmd(cmd: &mut Command, label: &str) -> Result<(), String> {
    let out = cmd
        .output()
        .map_err(|e| format!("cannot run {label}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let detail = stderr.trim();
    if detail.is_empty() {
        Err(format!("{label} exited with {}", out.status))
    } else {
        Err(format!("{label} failed: {detail}"))
    }
}
