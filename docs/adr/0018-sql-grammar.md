# ADR 0018: the SQL grammar is tree-sitter-sqlite3

## Context

Go code holds SQL in strings, for example the code that sqlc generates. To color it, the
injections (ADR [0017](0017-injections.md)) need a SQL grammar. SQL grammars are large, and the
binary limit is 15 MB.

## Decision

Use `tree-sitter-sqlite3` 0.1 (CC0), behind the default feature `lang-sql`. It also colors `.sql`
files.

| Crate | Compiled parser | Note |
|---|---|---|
| `tree-sitter-sqlite3` | 0.9 MB | SQLite's dialect |
| `tree-sitter-sequel` | 13.4 MB | better with Postgres; the binary would be about 27 MB |
| `tree-sitter-postgres` | 15.0 MB | Postgres only |
| `willbooster-tree-sitter-sql` | 0.2 MB | needs a fork of the tree-sitter runtime |
| `tree-sitter-sql` 0.0.2 | 0.1 MB | built for tree-sitter 0.19, very incomplete |

## Consequences

- The release binary grows from 13.09 MB to 13.97 MB.
- Postgres-only syntax (`::`, `ILIKE`, `FOR UPDATE SKIP LOCKED`, `sqlc.arg`) is a local parse
  error. The parser recovers after it, so the rest of the query keeps its colors. The `$` of `$1`
  is such an error too.
- The crate is new (0.1.0) and has one author. Its build script only compiles `parser.c` and
  `scanner.c`, and the two files include only `ctype.h`, `stdbool.h` and the tree-sitter header.
  Look at both again before an update.
- With grammar packs loaded at run time, the size limit does not apply to a grammar, and
  `tree-sitter-sequel` becomes the better choice.
