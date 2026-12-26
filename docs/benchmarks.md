# Benchmarks

Results of `cargo xtask bench` on the development machine (Apple Silicon, macOS 27).

## Phase 1 (2026-12-11)

| Measure | Value | Phase 1 target |
|---|---|---|
| release binary | 0.65 MB | < 2 MB |
| start-up to first frame | 5.9 ms | < 20 ms |
| peak RSS, 10 MB file | 34.0 MB | < 40 MB |

## Phase 2 (2026-12-11)

| Measure | Value | Phase 1 target |
|---|---|---|
| release binary | 1.93 MB | < 2 MB |
| start-up to first frame | 7.8 ms | < 20 ms |
| peak RSS, 10 MB file | 34.6 MB | < 40 MB |

The binary grew by the `regex` crate and the LSP client. With all `regex` features it was 2.17 MB;
ADR 0006 records the trimmed feature set. The spec sets no size limit for Phase 2 (Phase 3:
< 15 MB), but the Phase 1 limit still holds.

## Phase 3, after tree-sitter (2026-12-11)

| Measure | Value | Phase 3 target |
|---|---|---|
| release binary | 9.99 MB | < 15 MB |
| start-up to first frame (a Rust file, highlighted) | 19.6 ms | < 40 ms |
| peak RSS, 10 MB file | 34.8 MB | < 40 MB |

The start-up measure now opens `tests/fixtures/sample.rs`, so it includes the parser and the
highlight query. It sets `VIBI_BACKGROUND`, because the test terminal does not answer the background
query.

## Phase 3, final (`v0.3.0`, 2026-12-11)

| Measure | Value | Phase 3 target |
|---|---|---|
| release binary | 10.19 MB | < 15 MB |
| start-up to first frame (a Rust file, highlighted) | 20.4 ms | < 40 ms |
| peak RSS, 10 MB file | 35.0 MB | < 40 MB |

All Phase 3 targets pass. Incremental fuzzy filtering over 100,000 items runs in under 16 ms in
release (`tests/pickers.rs::picker_100k_items_under_16ms`). The picker keeps only the best 200
rows (`select_nth_unstable_by`, then a sort of 200), so the filter no longer sorts all matches.
The file list and grep run on a worker thread, so their time does not count against a frame.

## Injections and SQL (2026-12-23)

| Measure | `main` | with SQL and injections | Phase 3 target |
|---|---|---|---|
| release binary | 13.09 MB | 13.97 MB | < 15 MB |
| start-up to first frame (a Rust file, highlighted) | 22.9 ms | 22.2 ms | < 40 ms |
| peak RSS, 10 MB file | 35.3 MB | 35.2 MB | < 40 MB |

The SQLite grammar adds 0.9 MB (ADR 0019).

One typed char in the middle of a large file, parse only (release build):

| File | `main` | with injections | Regions |
|---|---|---|---|
| HTML, 30 KB | 0.3 ms | 1.7 ms | 470 |
| HTML, 500 KB | 4.3 ms | 30 ms | 7800 |
| Go, 30 KB | 0.1 ms | 0.9 ms | 210 |
| Go, 500 KB | 2.1 ms | 15 ms | 3500 |

The files repeat a small block, so they have far more regions than usual files. Most of the time
is the injections queries, which read the whole tree of each layer after each edit. A query of the
changed ranges only would remove most of it.

## Simplified code (2026-12-24)

A refactor of the whole code base that keeps the behavior. The numbers are medians. The two versions
took turns, because the machine was not idle.

| Measure | `main` | simplified | Phase 3 target |
|---|---|---|---|
| release binary | 14.02 MB | 13.96 MB | < 15 MB |
| start-up to first frame (a Rust file, highlighted) | 21.0 ms | 20.6 ms | < 40 ms |
| peak RSS, 10 MB file | 35.2 MB | 35.2 MB | < 40 MB |

The start-up difference is smaller than the spread between runs. The time from a key to its frame did
not change (1.9 ms).

The fuzzy matcher became faster. It now rejects a path before it allocates memory for all text, not
only for ASCII, and it no longer reads a path that matches a second time. `fuzzy::score` on 100,000
paths:

| Paths and query | `main` | simplified |
|---|---|---|
| ASCII, `ed` | 39.1 ms | 33.6 ms |
| ASCII, `cmdfile99` | 22.7 ms | 17.1 ms |
| ASCII, no match | 7.3 ms | 7.0 ms |
| with `ï` and `ç`, `ed` | 62.1 ms | 42.4 ms |
| with `ï` and `ç`, `çã99` | 47.7 ms | 28.3 ms |

## Find where startup time goes

Run `vibi --startuptime startup.out FILE`. The file lists each step of the startup with its time
(see `:help vibi`). The time is "loaded" when the first frame shows the file with its syntax colors
and vibi takes keys. The code is `src/startup.rs`; add a step with `startup::mark("what")`.
