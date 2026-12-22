# vibi: notes for agents

vibi is a terminal editor in Rust. It moves like vi and feels like Helix. It runs on macOS 27+ only.

vibi was previously called **lvi**. Old commits, branches and pull requests still use that name.
The GitHub repository was `dlisboa/lvi`; it is now `dlisboa/vibi`, and GitHub redirects the old URL.
Use `vibi` in all new code, docs and commit messages.

- Design: `docs/superpowers/specs/2026-12-11-vibi-design.md`
- Plan: `docs/superpowers/plans/2026-12-11-vibi.md` (tasks with checkboxes)
- Docs index: `docs/README.md`

## Commands

```sh
cargo xtask check        # fmt --check, clippy -D warnings, all tests
cargo test               # tests only
cargo xtask graph        # SVG and JSON graphs of modules, types, calls (docs/graph.md)
UPDATE_SNAPSHOTS=1 cargo test   # rewrite screen snapshots (review the diff)
```

Rust is in `~/.cargo/bin`. Add it to `PATH` if `cargo` is not found.

## Rules

- **Platform:** macOS only. Do not add `cfg` branches for other systems.
- **Edition 2024.** Use let-chains, let-else and `unsafe extern "C"` where they make the code clearer.
- **Dependencies:** only the crates in spec §4. A new crate needs a new ADR in `docs/adr/` and approval from the user.
- **Dependency rule:** `core` imports nothing from the project. `editor` imports `core`. `commands` imports `editor` and `core`. `ui` reads `editor` and never changes it. Only `app` and `term` touch the real terminal.
- **`unsafe`:** only in `src/term/sys.rs`, `src/testing/pty.rs` and `src/syntax/loader.rs`. Each block has a `// SAFETY:` comment.
- **Size:** each file starts with a `//!` doc. Each `pub` item has a `///` doc. A function is usually 25 lines or fewer, and never more than 40. A long `match` table is permitted.
- **No `unwrap()`** outside tests. Use `expect("reason")` only for a proven invariant.
- **Positions** in `core` and `editor` are char indices (`usize`) into the rope.
- **Tests first.** Write the failing test, see it fail, then write the code.
- **Docs in the same commit.** When behavior changes, update `docs/` and the walkthroughs in `docs/walkthroughs/` in the same commit.
- **Help pages.** Each command, key action, ex command, option and flag has a page in `help/` (see `docs/help.md`). `tests/help.rs` fails without one. Keep lines at 76 chars or fewer.

## Writing style: Simplified Technical English (ASD-STE100)

Use STE for docs, code comments and commit messages. The full checklist is in `docs/style.md`.
The reader is an expert developer. Do not explain general Rust, terminals or vi. Explain the parts
that are specific to vibi in depth.

| Not this | This |
|---|---|
| "We basically just go ahead and walk the tree until we find the leaf that we're looking for." | "Walk down the tree. At each node, use the char counts to select the child that holds the index." |
| `// This is kind of a hack to deal with the fact that Esc might be Alt` | `// A lone Esc can start an Alt sequence. Wait ESC_TIMEOUT for the next byte.` |
| "Fixed some stuff in the changeset code and also cleaned up things." | "Merge adjacent ops of the same kind in `ChangeSet::push`. Without the merge, `invert` produced zero-length deletes." |

## Commits

- Use Conventional Commits: `type(scope): subject`. The subject is imperative and has 72 characters or fewer.
- Add a body: a blank line, then text wrapped at 72 columns. Say what changed and why. Name each decision that a reviewer cannot see in the diff.
- Use a subject-only commit only for a very simple change: a typo, a rename or a version bump.
- **Do not add trailers.** No `Co-Authored-By`, no agent or session lines, no "Generated with" line.
- Write the message with `git commit -F <file>` or a heredoc.
