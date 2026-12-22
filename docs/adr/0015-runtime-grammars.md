# ADR 0015: load tree-sitter grammars at run time

## Context

The 17 embedded tree-sitter grammars grew the release binary from 2.8 MB to 13.0 MB (78% of the
binary). Users who want highlighting for more languages had to add grammar crates and rebuild vibi.
Neovim keeps its binary near 3 MB by loading parsers as shared libraries at run time.

## Decision

- Load grammar packs from `~/Library/Application Support/vibi/grammars/` (overridable with
  `VIBI_GRAMMARS_DIR`). Each pack is a directory `<name>/` with `parser.dylib` and
  `highlights.scm` (Markdown also has `inline.dylib` and `inline.scm`).
- Add `src/syntax/loader.rs` as the third place where `unsafe` is permitted (after `src/term/sys.rs`
  and `src/testing/pty.rs`). It calls macOS `dlopen` (`RTLD_NOW | RTLD_LOCAL`), `dlsym` and
  `dlerror` through `unsafe extern "C"`, checks `Language::abi_version()` against the linked
  `tree-sitter` runtime range, and never calls `dlclose`.
- Add `tree-sitter-language = "0.1"` as a direct dependency in `Cargo.toml` for
  `LanguageFn::from_raw`. It is already in `Cargo.lock` as a dependency of `tree-sitter`. No other
  crate is added.
- Lookup order for a language id: already-loaded cache, then a built-in static grammar (`lang-*`
  feature), then a pack in the grammars directory. Any unknown language id also checks
  `<grammars_dir>/<id>/parser.dylib` (`tree_sitter_<id>`) so users can drop in custom grammars
  without rebuilding vibi.
- Change `Cargo.toml` defaults to `default = []`. Add a `static-grammars` feature that enables all
  `lang-*` features for static builds and test coverage.
- Build packs with one shared C compiler driver (`src/syntax/builder.rs`) used by both
  `cargo xtask grammars` (from Cargo's local crate cache, offline) and `:grammar install` (from
  pinned upstream commits in the background). Warm every `.dylib` right after building so macOS
  validates its ad-hoc signature at install time instead of at editor startup.
- Keep vibi's own text-object queries (`src/syntax/queries/*.scm`) in the binary, with an optional
  override if `<pack>/textobjects.scm` exists.

## Consequences

- The default release binary drops from 13.0 MB to about 2.8 MB.
- Loading a warm pack adds under 0.5 ms to startup.
- A fresh install with no packs opens files without colors and tells the user to run
  `:grammar install <name>` (or `cargo xtask grammars`).
- `unsafe` is now permitted in `src/syntax/loader.rs`; update `CLAUDE.md` to record it.
