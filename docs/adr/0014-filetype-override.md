# ADR 0014: the filetype is a field of the document

## Context

vibi found the language of a file from its path (`editor::language::language_for`). Five places
called it: `Document::open`, the statusline, the sign column, the LSP and the picker preview. A file
with a misleading extension (`.jsonl`, `.yaml.tpl`) had no colors, and widen and narrow found no
syntax objects. The user wanted to set the filetype of an open buffer, and to set a rule in
`user_config.rs` for such files. Design: `docs/superpowers/specs/2026-12-17-filetype-override-design.md`.

## Decision

- `Document` stores its language id. `Document::language()` is the only answer to "what is the
  filetype of this buffer?". Every caller uses it. The path is not read again after the open.
- `Document::open` picks the id in this order: a user rule, then `language_for`.
- `Config::filetypes` holds the user rules, `(file name suffix, language id)`. A rule matches the end
  of the file name. The longest suffix wins. There are no globs, so there is no new crate (ADR 0006
  and the dependency rule are unchanged).
- `:filetype <id>`, `:set ft=<id>` and `:set filetype=<id>` set the filetype of the current buffer.
  `:filetype detect` removes the override. The override is not saved: another vibi process detects
  the file again.
- A file extension is also a name for its language (`sh`, `js`, `yml`), because users of Vim type
  these. The document stores the full id. `<Tab>` completes the full ids after `ft=`.
- The override is per buffer. It changes one `Document`: each window of that buffer shows it, and no
  other buffer changes, also not one with the same extension. To change all such files, use a user
  rule.
- Features that depend on the language (indent rules, `Options::language_indent`, `gcc`, reflow,
  inlay hints) read `Document::language()`, so they follow the override. `language()` has no fallback
  to the path or the first line: a fallback could not show "no language" after
  `:filetype detect`, and it would skip the user rules.
- A change of language on a buffer with a language server sends `didClose` and then `didOpen` with
  the new `languageId`.
- We did not choose these options:
  - Override only `doc.syntax`: the statusline, sign column and LSP would still read the extension.
  - Rewrite the extension in the path: it breaks `:w` and all features that use the path.

## Consequences

- A buffer with no path has no language until `:filetype` or a first save, also when its first line
  is a `#!` line. So `gcc` fails in it until then.
- A file name that needs two languages (YAML with template strings) gets one grammar. There are no
  injections.
- A user rule needs a rebuild, as all of `user_config.rs` does (ADR 0004).
- `:filetype` is not the Vim command `:filetype on|off`. vibi has no such switch.
