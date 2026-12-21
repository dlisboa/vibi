//! File-system lookup for `.editorconfig` files.
//!
//! `load` walks ancestor directories from a file up to `/`, stopping at
//! the first `.editorconfig` whose preamble sets `root = true`. It then
//! merges matching sections from farthest ancestor to nearest so closer
//! files win.

use std::fs;
use std::path::Path;

use crate::core::editorconfig::{self, EditorConfig, File};
use crate::editor::root::{absolute, working_dir};

/// Load and resolve `.editorconfig` properties for `path`.
///
/// A relative `path` is resolved lexically against the current working
/// directory. Missing or unreadable `.editorconfig` files are skipped.
pub fn load(path: &Path) -> EditorConfig {
    load_from(path, &working_dir())
}

/// As [`load`], resolving a relative `path` against `cwd`.
pub fn load_from(path: &Path, cwd: &Path) -> EditorConfig {
    let abs = absolute(path, cwd);
    let Some(start) = abs.parent() else {
        return EditorConfig::default();
    };
    let mut found: Vec<(String, File)> = Vec::new();
    for dir in start.ancestors() {
        let candidate = dir.join(".editorconfig");
        let Ok(text) = fs::read_to_string(&candidate) else {
            continue;
        };
        let file = editorconfig::parse(&text);
        let is_root = file.root;
        if let Some(rel) = relative_slash_path(&abs, dir) {
            found.push((rel, file));
        }
        if is_root {
            break;
        }
    }
    found.reverse();
    let refs: Vec<(&str, &File)> = found.iter().map(|(r, f)| (r.as_str(), f)).collect();
    editorconfig::resolve(&refs)
}

/// The path of `file` relative to `dir`, joined with `/`.
fn relative_slash_path(file: &Path, dir: &Path) -> Option<String> {
    let rel = file.strip_prefix(dir).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::editorconfig::{IndentSize, IndentStyle};
    use crate::core::line_ending::LineEnding;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target/test-tmp")
            .join(format!("editorconfig-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn walks_ancestors_merges_closest_and_stops_at_root() {
        let base = temp("walk_root");
        let sub = base.join("repo/pkg/src");
        fs::create_dir_all(&sub).unwrap();
        fs::write(
            base.join(".editorconfig"),
            "[*]\nindent_size = 8\nend_of_line = crlf\n",
        )
        .unwrap();
        fs::write(
            base.join("repo/.editorconfig"),
            "root = true\n[*]\nindent_style = space\nindent_size = 4\ntrim_trailing_whitespace = true\n",
        )
        .unwrap();
        fs::write(
            base.join("repo/pkg/.editorconfig"),
            "[src/*.rs]\nindent_size = 2\n",
        )
        .unwrap();

        let cfg = load_from(&sub.join("lib.rs"), &base);
        assert_eq!(cfg.indent_style, Some(IndentStyle::Space));
        assert_eq!(cfg.indent_size, Some(IndentSize::Spaces(2)));
        assert_eq!(cfg.trim_trailing_whitespace, Some(true));
        // Stopped at repo/.editorconfig (`root = true`), so base's crlf is ignored.
        assert_eq!(cfg.end_of_line, None);
    }

    #[test]
    fn resolves_relative_paths_against_cwd() {
        let base = temp("relative");
        fs::create_dir_all(base.join("a/b")).unwrap();
        fs::write(
            base.join(".editorconfig"),
            "root = true\n[a/b/*.go]\nindent_style = tab\ntab_width = 4\nend_of_line = lf\n",
        )
        .unwrap();

        let cfg = load_from(Path::new("b/main.go"), &base.join("a"));
        assert_eq!(cfg.indent_style, Some(IndentStyle::Tab));
        assert_eq!(cfg.tab_width, Some(4));
        assert_eq!(cfg.end_of_line, Some(LineEnding::Lf));
    }
}
