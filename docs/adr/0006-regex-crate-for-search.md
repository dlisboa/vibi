# ADR 0006: Use the `regex` crate for search and substitute

Status: accepted · 2026-12-11

## Context

Phase 1 search is literal. `/`, `:s` and `:g` need regular expressions. A correct and fast regex
engine is a large project. Spec §4 lists `regex` as an approved dependency for Phase 2.

## Decision

Use `regex` 1.x. The search syntax is the syntax of the `regex` crate, with these additions from vi:

- `\<` and `\>` (word boundaries) become `\b`.
- `\c` anywhere in the pattern makes it case-insensitive; `\C` makes it case-sensitive.
- Smartcase: without `\c` or `\C`, a pattern with no upper-case letter is case-insensitive.

`core::search::Pattern` does the translation once. `SearchState` keeps the compiled pattern, so
the highlight and `n` do not compile it again.

## Consequences

- `(`, `)`, `|`, `+` and `?` are operators, as in Vim's "very magic" mode, not literal chars as
  in Vim's default mode. Write `\(` for a literal `(`.
- Patterns run with `(?m)` enabled so `^` and `$` match line starts and ends. Matches can cross
  line breaks with `\n`, `\s+`, `(?s)` or negated classes such as `[^x]+`.
- One more crate, with its own dependencies (`regex-syntax`, `aho-corasick`, `memchr`).
- vibi builds `regex` with only the features `std`, `perf`, `unicode-case` and `unicode-perl`
  (added at the Phase 2 gate). Case folding and `\w`, `\d`, `\s`, `\b` stay Unicode-aware. The
  Unicode property classes (`\p{Greek}`, `\p{Lu}`) are not available. This keeps the release
  binary under 2 MB: 1.93 MB instead of 2.17 MB.
