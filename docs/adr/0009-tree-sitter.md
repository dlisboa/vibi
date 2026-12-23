# ADR 0009: tree-sitter for syntax highlighting

## Context

Phase 3 needs syntax colors and, in Task 3.3, syntax-aware text objects and `<A-o>`. Spec §4
lists `tree-sitter` and the grammar crates as Phase 3 dependencies. Regex-based highlighting
(as in Vim) is wrong in many cases and gives no tree for text objects.

## Decision

- Use `tree-sitter` 0.27 and the grammar crates for Rust, TOML (`tree-sitter-toml-ng`),
  Markdown (`tree-sitter-md`, the block grammar), JSON, Python, JavaScript, TypeScript and TSX,
  Go, Bash, C, Lua, HTML, CSS and YAML.
- Each grammar is a default-on cargo feature `lang-<name>`. `cargo build --no-default-features
  --features lang-rust` builds a small binary with one language.
- Use the highlight queries that the grammar crates ship (`HIGHLIGHTS_QUERY`). No query files are
  copied into vibi, so there is no license text to keep. The grammar crates are MIT licensed.
- Do the highlighting with `tree_sitter::Query` and `QueryCursor` on the visible lines. Do not use
  `tree-sitter-highlight`: vibi needs only the captures in a byte range, not its event stream.
- Parse on the main thread. Compile each query on first use of its language.

## Consequences

- The release binary grows from 2.0 MB to 10.0 MB (the C parsers). The Phase 3 limit is 15 MB.
- Start-up with a Rust file is 19.6 ms (parser, query, first frame). Compiling all queries at
  start-up took about 50 ms, so each query compiles on first use.
- The build needs a C compiler (Xcode command-line tools, present on any macOS that builds Rust).
- No injections at first. ADR [0017](0017-injections.md) adds them.
- Ruby came later: ADR [0011](0011-ruby-grammar.md).
