# Proposal: load the grammars at run time

Status: proposal. Branch `exp/runtime-grammars`. Nothing here is merged. The visual
version is [runtime-grammars.html](runtime-grammars.html).

## Problem

The release binary is 13.3 MB. We measured each part by building lvi without it:

| Part | Size |
|---|---|
| 17 tree-sitter grammars | 10.6 MB (79%) |
| Editor, LSP client, `regex`, tree-sitter runtime | 2.8 MB (21%) |

A grammar compiles to large tables (`ts_parse_table`, `ts_small_parse_table`, `ts_lex`).
The linker puts them in the binary as read-only data. Neovim has a 3 MB binary because it
loads parsers from shared libraries at run time.

## Idea

Build each grammar as a shared library (`parser.dylib`). Put it in a pack folder with its
highlight query. When a file of that language opens, `dlopen` the library, find
`tree_sitter_<name>`, and build a `tree_sitter::Language` from it.

```
~/Library/Application Support/lvi/grammars/
    rust/       parser.dylib   highlights.scm
    markdown/   parser.dylib   inline.dylib   highlights.scm   inline.scm
    toml/       parser.dylib   highlights.scm
```

Lookup order: a grammar that is built in (`lang-*` feature), then the pack folder.

## What we measured

We built all grammars with `cc -O2 -shared -fPIC` and stripped them. All 19 parsers
(TypeScript and Markdown have two each) are 11.1 MB on disk and 1.3 MB gzipped.

| Parser | Size | gzip |
|---|---|---|
| ruby | 2.15 MB | 0.18 MB |
| tsx | 1.50 MB | 0.15 MB |
| typescript | 1.45 MB | 0.15 MB |
| bash | 1.40 MB | 0.19 MB |
| rust | 1.14 MB | 0.12 MB |
| c | 0.66 MB | 0.08 MB |
| python | 0.48 MB | 0.07 MB |
| javascript | 0.45 MB | 0.05 MB |
| markdown, markdown_inline | 0.41 MB each | 0.07 MB each |
| go, yaml, css, dockerfile, fish, lua, html, toml, json | 0.25 MB or less | |

The spike `examples/runtime_grammar.rs` loads a library with `dlopen`/`dlsym` and parses a
file with the `tree-sitter` 0.27 crate that lvi links.

- Rust (20 KB file), Python and Bash parse with no errors. Parse times match the built-in
  grammars.
- A missing library, and a missing symbol, give a clear error.
- `dlopen` plus `dlsym` takes 0.2 to 0.7 ms.
- **The first load of a new file takes 40 to 400 ms.** macOS checks the code signature of
  the new file once. The installer must load each library once after it builds it.
- The compiler signs the library (ad-hoc), and it loads without extra steps. The binary
  must not use the hardened runtime with library validation.

## Distribution

| | A. Download built packs | B. Build from source (recommended) | C. Build from the repo |
|---|---|---|---|
| Command | `:grammar install rust` | `:grammar install rust` | `cargo xtask grammars` |
| Source | a release asset, about 0.1 MB | the grammar repo at a pinned commit | the crates that Cargo has |
| Needs | release pipeline, public repo | network, `git`, `cc` | a checkout of lvi |
| Time | about 1 s | 2 to 10 s for each grammar | 1 to 2 min for all |
| Trust | checksums in lvi | you build a pinned commit | the same crates as today |

B and C use the same builder and the same pack folder. Do C first, then B. A needs a
release pipeline that lvi does not have.

## Changes in lvi

- New `src/syntax/loader.rs`: `dlopen`, `dlsym`, the ABI check
  (`Language::abi_version` against the runtime range), and a clear error.
- `languages.rs` asks the loader when no grammar is built in. The highlight query comes
  from the pack. Our own text-object queries (`src/syntax/queries/`) stay in the binary.
- New `:grammar install|list|remove`, a pack line in `lvi --health`, and `grammars.toml`
  (name, repo, commit, subdirectory).
- Cargo: `default = []`. Add a `static-grammars` feature with all `lang-*` features. Tests
  and `cargo xtask check` use it, so they need no install.
- A missing grammar: the file opens without colors, and the message line says
  `No rust grammar: :grammar install rust`. An install can run in the background and send
  an `Event` when it ends.

## Rules that change

- `unsafe` is allowed only in `src/term/sys.rs` and `src/testing/pty.rs`. The loader needs a
  third place. This needs a new ADR and an edit of `CLAUDE.md`.
- `tree-sitter-language` becomes a direct dependency (needed for `LanguageFn`). It is in
  the dependency tree already. This needs an ADR and your approval.

## Risks

- **ABI.** A parser built for another tree-sitter ABI can fail to load. `grammars.toml`
  pins go with the `tree-sitter` version, and the error shows both ABI numbers.
- **Code from disk.** A library runs as code. Packs come only from our own build (B, C) or
  from a checksum (A).
- **First use.** A new machine has no colors until the install ends, and the first load
  can take 40 to 400 ms once.

## Plan

1. Loader and pack format, with Rust as the first pack. Tests build a pack in the test run.
2. `cargo xtask grammars` (C), then `:grammar install` (B) with the first-load warm-up.
3. Missing-grammar message, background install, `--health`, docs and ADRs.
4. Change the defaults, move the tests to `static-grammars`, update `docs/benchmarks.md`.
   Expected binary: about 2.8 MB.

## Decisions needed

1. Do we do it? The gain is the binary size only (13.3 MB to about 2.8 MB). Start-up and
   parse speed do not change.
2. Distribution: B with C first, or A?
3. Keep a few small grammars built in (JSON, TOML, HTML: about 0.1 MB together)?
4. Install only on request, or in the background when a file needs a grammar?
