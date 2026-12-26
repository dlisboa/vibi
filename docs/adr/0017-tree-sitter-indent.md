# ADR 0017: indent queries for `=`, `o`, `O` and `<CR>`

## Context

Without a language server that formats a range, `=` used bracket and keyword rules
(`core::indent`). The rules placed each line from the line above it, so one error moved all later
lines. On well-formatted code, `=G` changed 4% to 95% of the lines. It also moved lines in Python
and YAML, where the indent is part of the syntax.

## Options

| Option | Cost | Result |
|---|---|---|
| better rules | no size, work in Rust for each language | stays a guess at the syntax |
| tree-sitter indent queries | one query file for each language | reads the structure; needs the rules for code with errors |
| external formatter | no size, the user installs tools | exact, but it also rewraps lines; no help for `o` and `<CR>` |

## Decision

- Use indent queries on the tree that vibi has for highlighting. No new crate.
- Write the queries for vibi (`src/syntax/queries/indent/`), as for the text objects. The grammar
  crates ship none, and a query from another editor can need another grammar version.
- Keep the bracket rules. They answer for a line in a syntax error, and for a language without a
  query.
- `=` leaves Python, YAML and Markdown unchanged. It does the same for HTML without a tree.
- `=`, `o`, `O` and `<CR>` use one engine (`editor::indent`).

## Consequences

Lines that `=G` changes in well-formatted code (2026-12-23, system sources and vibi):

| Language | Rules | Queries |
|---|---|---|
| Rust | 5.6% | 0.6% |
| Go | 4.1% | 0.0% |
| C | 5.4% | 1.4% |
| JavaScript | 29.6% | 0.0% |
| Ruby | 54.7% | 1.1% |
| Lua | 29.0% | 1.2% |
| Shell | 60.4% | 1.4% |
| Fish | 32.5% | 0.8% |

- HTML has no number: the files of the sample were generated and not indented consistently.
- TypeScript, TSX and HTML have tests (`tests/syntax_indent.rs`), but no sample.
- The release binary grows by 17 KB.
- `=G` takes 52 ms on 6,000 lines of Rust. A new line takes less than 1 ms.
- There are no injections. CSS and JavaScript in HTML keep their relative indent. ADR
  [0018](0018-injections.md) added injections later: a script now indents with the JavaScript
  query, and CSS still keeps its relative indent (`docs/syntax.md`).
