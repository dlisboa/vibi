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

## Runtime tree-sitter grammars (ADR 0015, 2026-12-20)

| Measure | Static (`main`) | Runtime grammars | Delta |
|---|---|---|---|
| release binary | 12.95 MB | 2.91 MB | -77.5% (-10.04 MB) |
| `cargo xtask bench` (PTY, `sample.rs`, highlighted) | 21.6 ms | 20.3 ms | -1.3 ms |
| `--startuptime` (PTY, `sample.rs`, highlighted) | 21.8 ms | 14.5 ms | -7.3 ms (-33%) |
| `--startuptime` (headless, `src/app.rs`, 25 KB) | 20.6 ms | 15.1 ms | -5.5 ms (-27%) |
| `--startuptime` (headless, `README.md`, 2 layers) | 8.3 ms | 7.6 ms | -0.7 ms |
| peak RSS, 10 MB file | 35.0 MB | 35.1 MB | +0.1 MB |

Loading a warmed runtime pack (`dlopen` + `dlsym` + ABI check + read `highlights.scm`) takes
0.25–0.35 ms. Moving grammars out of the binary drops the binary from 12.95 MB to 2.91 MB and
eliminates paging in unused parse tables at startup. Concurrent query compilation and parsing
(plus overlapping editor startup with the terminal background probe) further cuts time to the
first highlighted frame.

## Find where startup time goes

Run `vibi --startuptime startup.out FILE`. The file lists each step of the startup with its time
(see `:help vibi`). The time is "loaded" when the first frame shows the file with its syntax colors
and vibi takes keys. The code is `src/startup.rs`; add a step with `startup::mark("what")`.
