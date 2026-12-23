# Filetype override Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Set the filetype of an open buffer (`:filetype yaml`, `:set ft=yaml`), and map file name suffixes to filetypes in `user_config.rs`.

**Architecture:** `Document` stores its language id. `Document::language()` is the one answer. User rules (`Config::filetypes`) win over the built-in detection (`language_for`) when a file opens. A change of language reparses the buffer and re-attaches the language server.

**Tech Stack:** Rust 2024, tree-sitter grammars already in the tree. No new crate.

**Spec:** `docs/superpowers/specs/2026-12-17-filetype-override-design.md` and `docs/adr/0014-filetype-override.md`.

## Global Constraints

- macOS only. No new `cfg` branches. No new crate.
- Tests first: write the failing test, see it fail, then write the code.
- No `unwrap()` outside tests. Each file starts with `//!`. Each `pub` item has `///`. A function is at most 40 lines.
- `core` imports nothing from the project. `config` must not import `editor` (so rules store raw ids and `editor::language` checks them).
- Docs and `help/` pages change in the same commit as the behavior (each task lists them). Help lines are 76 chars or fewer. `tests/help.rs` fails without a page.
- STE writing style (`docs/style.md`) for docs, comments and commits. Conventional Commits with a body. No trailers.
- Run `cargo xtask check` before each commit. Commit and push after each task.

## Review Focus

Each line has its test in the task named in brackets.

1. A rule suffix that equals the whole file name (`.jsonl` as a file named `.jsonl`) matches. [Task 1]
2. A user rule with an unknown id is skipped, and built-in detection runs. It does not leave the buffer with no language. [Task 1]
3. `:filetype yaml` on a buffer with no path works, and does not touch the LSP. [Task 3]
4. `:filetype` on text over `MAX_BYTES` stores the id, shows "too large for syntax colors" and does not crash. [Task 3]
5. Undo and edits after `:filetype` keep the override. Stale widen stacks of the old language do not survive the change. [Task 3]

---

### Task 1: User rules and detection

**Files:**
- Create: `src/config/filetypes.rs`
- Modify: `src/config/mod.rs` (add `pub mod filetypes;` and field `pub filetypes: filetypes::Filetypes`, default empty)
- Modify: `src/editor/language.rs` (add `detect`, `known_id`, `known_ids`)
- Modify: `src/syntax/languages.rs` (add `pub fn ids() -> impl Iterator<Item = &'static str>`)
- Modify: `src/config/user_config.rs` (add a doc example), `docs/configuration.md`, `docs/syntax.md`

**Interfaces:**
- Produces:
  - `Filetypes` (`Debug, Clone, Default`), `Filetypes::add(&mut self, suffix: &'static str, id: &'static str)`, `Filetypes::find(&self, file_name: &str) -> Option<&'static str>`: the id of the longest suffix that `file_name` ends with. The check is case-sensitive. `file_name == suffix` matches.
  - `editor::language::detect(rules: &Filetypes, path: &Path, first_line: &str) -> Option<&'static str>`: a rule whose id passes `known_id`, else `language_for`.
  - `editor::language::known_id(id: &str) -> Option<&'static str>`: the canonical id if it has a grammar (`languages::ids`) or `language_for` can return it (`cpp`, `javascriptreact`).
  - `editor::language::known_ids() -> Vec<&'static str>`: sorted, no duplicates.

- [x] **Step 1: Write the failing tests** in the `tests` module of `src/config/filetypes.rs` and of `src/editor/language.rs`:
  - `find(".yaml.tpl")` with rules `(".tpl","json")` and `(".yaml.tpl","yaml")` returns `Some("yaml")`. `find("a.tpl")` returns `Some("json")`. `find("a.rs")` returns `None`. `find(".jsonl")` with rule `(".jsonl","json")` returns `Some("json")`.
  - `detect` with rule `(".yaml.tpl","yaml")` on `deploy.yaml.tpl` returns `Some("yaml")`. With rule `(".json","yaml")` on `a.json` it returns `Some("yaml")` (the rule wins).
  - `detect` with rule `(".foo","nonsense")` on `a.foo` returns `None`. On `a.foo` with first line `#!/bin/bash` it returns `Some("shellscript")`.
  - `detect` with no rules equals `language_for` on `main.rs`.
  - `known_id("yaml") == Some("yaml")`, `known_id("cpp") == Some("cpp")`, `known_id("nonsense") == None`.
- [x] **Step 2: Run** `cargo test filetypes language` — expected: FAIL (items not defined).
- [x] **Step 3: Implement** the interfaces above. `Filetypes` keeps a `Vec<(&'static str, &'static str)>`.
- [x] **Step 4: Docs.** `user_config.rs` doc example: `cfg.filetypes.add(".yaml.tpl", "yaml");`. `docs/configuration.md`: a section "Filetypes by file name" with the match rule (suffix, longest wins, rule beats built-in, unknown id skipped). `docs/syntax.md`: change the detection diagram to show the rules first.
- [x] **Step 5: Run** `cargo xtask check` — expected: PASS.
- [x] **Step 6: Commit** `feat(config): map file name suffixes to filetypes`. The body names the decision: a suffix match, not a glob, to avoid a new crate.

### Task 2: The document stores its language

**Files:**
- Modify: `src/editor/document.rs` (field, getter, `set_language`, `open`), `src/editor/mod.rs` (callers at `Document::open`, lines near 573 and 841; `update_sign_columns`), `src/editor/arglist.rs`, `src/ui/statusline.rs` (`file_type`), `src/app/lsp.rs` (the three `language_for` calls and `attach`), `src/ui/picker.rs` (`load_preview`) and its callers (pass the rules)
- Test: `tests/syntax.rs`

**Interfaces:**
- Consumes: `detect`, `Filetypes` (Task 1).
- Produces:
  - `Document::language(&self) -> Option<&'static str>`.
  - `Document::set_language(&mut self, language: Option<&'static str>) -> bool` (stores the id, then parses as before; the return value is unchanged).
  - `Document::open(id: DocId, path: &Path, rules: &Filetypes) -> Result<(Document, String), String>`.
  - `app::lsp::attach(lsp, path, root, language: Option<&'static str>) -> Option<u32>` (takes the language, not the text).

- [x] **Step 1: Write the failing test** `rule_sets_language_on_open` in `tests/syntax.rs`: write `deploy.yaml.tpl` with `a: 1\n` to a temp dir. `Document::open` with rule `(".yaml.tpl","yaml")` gives `language() == Some("yaml")` and `syntax.is_some()`. With empty rules it gives `None` and `syntax.is_none()`.
- [x] **Step 2: Run** `cargo test --test syntax rule_sets_language` — expected: FAIL (does not compile).
- [x] **Step 3: Implement** the interfaces. Pass `&editor.config.filetypes` from each `open` caller. Replace every other `language_for(path, ..)` call outside `editor/language.rs` with `doc.language()`. `load_preview` has no document: give it the rules and call `detect`.
- [x] **Step 4: Run** `cargo xtask check` — expected: PASS. The snapshot tests must not change.
- [x] **Step 5: Commit** `refactor(editor): store the language on the document`. The body says why: the statusline, sign column, LSP and preview must agree with the buffer.

### Task 3: `:filetype` and `:set ft`

**Files:**
- Create: `src/editor/filetype.rs` (`impl Editor`), `src/commands/ex/filetype.rs`, `help/ex/filetype.md`, `help/options/filetype.md`
- Modify: `src/editor/mod.rs` (`mod filetype;`), `src/commands/ex/mod.rs` (register `filetype::COMMANDS`), `src/commands/ex/set.rs` (handle `ft`/`filetype` words), `docs/ex.md`, `docs/syntax.md`, `docs/widen.md`, `docs/walkthroughs/` (one step in the syntax walkthrough), the generated `docs/reference/ex-commands.md` (regenerate the way earlier ex commands did: see `git log -- docs/reference`)
- Test: `tests/ex.rs`, `tests/widen.rs`

**Interfaces:**
- Consumes: `Document::language`, `Document::set_language`, `known_id`, `known_ids`, `detect`.
- Produces:
  - `Editor::set_filetype(&mut self, id: &str) -> Result<String, String>`: the message for the user. Unknown id: `E474: Unknown filetype: {id} (known: {comma list})`.
  - `Editor::detect_filetype(&mut self) -> String`: drops the override, detects again with the rules, and returns the message.
  - `Editor::filetype_text(&self) -> String`: `filetype=yaml`, or `filetype=` for none.
  - Both setters push `ExRequest::Lsp(LspAction::Reattach)` (Task 4) only if the language changed and the buffer has a path. Until Task 4 the variant does not exist: add it in this task as a no-op match arm in `run_lsp_action`, and Task 4 fills it.
  - `ex::filetype::set_word(editor: &mut Editor, word: &str) -> Option<Result<Option<String>, String>>`: `None` if `word` is not `ft`, `filetype`, `ft?`, `filetype?`, `ft=x` or `filetype=x`. `ft=` (empty) is `E474: Invalid argument`.
  - The command: name `filetype`, abbrev `filet`, alias `ft`, no bang, takes args. No args shows the text. `detect` calls `detect_filetype`. Else `set_filetype`.

- [x] **Step 1: Write the failing tests:**
  - `tests/ex.rs::filetype_sets_language`: `Harness::new("a: 1|")`, keys `:filetype yaml<CR>`. Assert `current().1.language() == Some("yaml")`, `syntax.is_some()`, and `message()` is `filetype=yaml`. This is also review focus 3 (no path).
  - `filetype_unknown_is_error`: `:filetype nonsense<CR>` shows a message that starts with `E474: Unknown filetype: nonsense (known: `. The language stays `None`.
  - `set_ft_forms`: `:set ft=json`, `:set filetype=yaml`, `:set ft?` (message `filetype=yaml`), `:ft json`.
  - `filetype_detect_restores`: a buffer opened with a rule for `.yaml.tpl`; `:filetype json` then `:filetype detect` gives `Some("yaml")`. Review focus: on a no-path buffer, `detect` gives `None`.
  - `filetype_too_large`: a buffer of `MAX_BYTES + 1` bytes; `:filetype json` stores `Some("json")`, `syntax.is_none()`, and the message contains `too large for syntax colors`.
  - `filetype_survives_undo_and_edit`: after `:filetype json`, type `x`, then `u`: `language()` is still `Some("json")`, and the incremental highlight still works (`syntax.is_some()`).
  - `tests/widen.rs::filetype_change_resets_widen`: with `a: [1, 2]` and no filetype, press `<C-9>` once. Run `:filetype yaml`. Press `<C-9>`. The selection is the one that the YAML ladder gives from the cursor, not a step above the old stack.
- [x] **Step 2: Run** `cargo test --test ex --test widen filetype` — expected: FAIL.
- [x] **Step 3: Implement** the interfaces. `set_filetype` calls `known_id`, then `doc.set_language(Some(id))` (a `false` result appends ` (too large for syntax colors)` as `Document::open` does), then resets `view.widen` in every view of the document. `set()` in `set.rs` calls `filetype::set_word` before `apply`.
- [x] **Step 4: Help and docs.** `help/ex/filetype.md` (`:filetype`, `:ft`, `detect`, an example with `.yaml.tpl`). `help/options/filetype.md` with front matter tags `'filetype'` and `'ft'` (copy the layout of `help/options/tabstop.md`, but say "buffer-local, not in `:set` listing"). `docs/ex.md`, `docs/syntax.md` (new section "Set the filetype"), `docs/widen.md` (one line: the ladder follows the filetype), the walkthrough step.
- [x] **Step 5: Run** `cargo xtask check` — expected: PASS (`tests/help.rs` finds the page).
- [x] **Step 6: Commit** `feat(ex): add :filetype and :set ft`. The body names two decisions: `ft` is buffer-local so `set.rs` handles it before `OPTION_SPECS`, and a language change resets the widen stacks.

### Task 4: Re-attach the language server

**Files:**
- Modify: `src/editor/mod.rs` (`LspAction::Reattach`), `src/app/lsp.rs` (`run_lsp_action` arm), `docs/lsp.md`
- Test: `tests/lsp.rs`

**Interfaces:**
- Consumes: `ExRequest::Lsp(LspAction::Reattach)` pushed by Task 3.
- Produces: `LspAction::Reattach`: for the current buffer, send `didClose` if the buffer is in `LspState::open`, remove it from `open` and `no_server`, set `doc.lsp = None`. The next `sync_lsp` runs `attach_doc` with `doc.language()`, which sends `didOpen` with the new `languageId`.

- [x] **Step 1: Write the failing test** `filetype_change_reopens_document` in `tests/lsp.rs`, with the fake server of the existing tests: open `a.json`, wait for `didOpen` with `languageId` `json`, run `:filetype yaml`. Assert the notification log has `didClose` for the URI, then `didOpen` with `languageId` `yaml`. A second test: a buffer with no server stays without one and does not panic.
- [x] **Step 2: Run** `cargo test --test lsp filetype_change` — expected: FAIL.
- [x] **Step 3: Implement** the arm in `run_lsp_action` (all in `app/lsp.rs`, reuse the `didClose` code of the closed-document loop through a small helper `close_doc(lsp, id)`).
- [x] **Step 4: Docs** `docs/lsp.md`: a line in the lifecycle table: a change of filetype closes and opens the document again.
- [x] **Step 5: Run** `cargo xtask check` — expected: PASS.
- [x] **Step 6: Commit** `feat(lsp): reopen the document when the filetype changes`. The body says why: `languageId` is fixed at `didOpen`, so the server needs a new open to treat the text as the new language.
