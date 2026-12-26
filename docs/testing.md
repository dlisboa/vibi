# Testing

vibi has three test layers. Each layer runs more of the real program than the layer before it.

```mermaid
flowchart LR
  unit["1. unit and table tests<br/>core: pure functions"] --> harness["2. headless harness<br/>the real App + TestBackend"]
  harness --> pty["3. the real binary in a pty<br/>bytes → VT parser → Surface"]
  pty --> shots["pictures<br/>SVG and PNG"]
```

Run all of them with `cargo test`, or with `cargo xtask check`, which also runs `fmt`, `clippy`,
the doc-reference check and the generated-docs check.

## 1. Unit and table tests

`core` is pure: no I/O, no terminal. Its tests are in each file (`#[cfg(test)] mod tests`) and in
`tests/motions.rs`.

### Cursor markup

Tests write text and cursors in one string. `|` marks a cursor: the char after `|` is under the
cursor. `testing::markup::parse` and `render` convert between the two forms.

```rust
case("fo|o\n\nbar", W, None, "foo\n|\nbar");   // w from the second o stops at the empty line
```

### How to add a motion test

1. Open `tests/motions.rs`.
2. Add a `case(before, motion, count, after)` line to the test for that motion. Use `fails(before,
   motion)` for a motion that must not move.
3. Run `cargo test --test motions`.

## 2. The headless harness

`testing::harness::Harness` runs the real `App` with a `TestBackend`. There is no terminal and no
thread of its own. `keys` sends keys in Vim notation as events, then draws one frame. After each key,
`keys` waits for the background jobs of the pickers (`App::settle`); the fake clock jumps over the
debounce of live grep. `keys_nowait` does not wait, for a test that types while a job runs.
`tick(ms)` moves the fake clock and runs the timers.

```rust
let mut h = Harness::new("foo |bar baz");
h.keys("cwqux<Esc>");
assert_eq!(h.markup(), "foo qu|x baz");
assert_eq!(h.mode(), Mode::Normal);
```

| Method | Returns |
|---|---|
| `text()` | the text of the buffer |
| `markup()` | the text with `|` at each cursor |
| `mode()`, `message()` | the mode and the message line |
| `screen()` | the last frame as text |
| `assert_screen(name)` | compares the frame with a snapshot |

Integration tests that use the harness: `tests/normal_keys.rs`, `operators.rs`, `insert.rs`,
`search.rs`, `scroll.rs`, `ex.rs`, `screens.rs`, `picker_async.rs` (a fake file lister in
`App::file_lister`, a gate that holds the listing, and a `sh -c 'sleep 30'` child that must die when
the picker closes). Tests that write files use a new directory under
`target/test-tmp/<test name>/`.

### Snapshots

`testing::snapshot::assert_screen(name, surface, cursor)` compares a frame with
`tests/snapshots/<name>.txt`. The file has a header line with the cursor, then each row.

1. If the file is missing, the test writes it and **fails**. Review the new file, then run the test
   again.
2. If the frame changed on purpose, run `UPDATE_SNAPSHOTS=1 cargo test`, then review the diff.

Each snapshot also writes `target/shots/<name>.svg`, a picture of the frame.

## 3. The real binary in a pty

`tests/e2e_pty.rs` starts the compiled `vibi` on a pseudo-terminal (`testing::pty::Pty`), types keys,
and replays the output with `testing::vt::Screen`.

- `Pty::spawn` uses `openpty`, `setsid` and `TIOCSCTTY`, so vibi has a real controlling terminal of
  a known size. `resize` sends `SIGWINCH`.
- `write_keys` encodes Vim notation as terminal bytes (`encode_key`). After `<Esc>` it waits 60 ms,
  longer than the 25 ms Esc timeout, so the next key is not read as an Alt key.
- `Screen` accepts only the escape sequences in [terminal.md](terminal.md). Others go to
  `Screen::unsupported`, and the test `only_documented_escapes` fails.

The pty tests check what the harness cannot: raw mode, the alternate screen, the resize signal, the
restore after a panic (`VIBI_DEBUG_PANIC=1`), crash recovery (`VIBI_DEBUG_PANIC='<C-y>'` panics when
that key arrives), and the exact bytes on the wire.

### `vibi --headless`

For a quick check by hand or from a script, without a terminal:

```sh
vibi --headless --size 60x10 --keys 'dd:w<CR>' --print-screen --print-text notes.txt
```

The exit status is 1 if the final message is an error. `--headless` takes several files and `-O` or
`-o`, as `vibi` does: `vibi --headless -O a.rs b.rs --print-screen` prints two windows.

## The files of the user

vibi keeps two things in `~/Library/Application Support/vibi`: the list of recent files and the text
from a crash. It also writes the macOS clipboard. A test must not change them.

- `Editor::recent_store` and `Editor::recovery_dir` hold the paths. Both are `None` in a new `Editor`,
  so the harness and `vibi --headless` do not read or write these files. Only `main.rs:edit`, the
  editor in a terminal, sets the paths.
- `Registers::system_clipboard` is false in a new `Editor`, so `"+` is private there too. Only
  `main.rs:edit` sets it.
- A pty test starts that editor. `tests/e2e_pty.rs:spawn` gives it a `HOME` under `target/test-tmp/`.
  Always start vibi with this function. The `HOME` does not protect the clipboard: a pty test must
  not use `"+`.
- A test that needs the list calls `Editor::use_recent_store` with a path under `target/test-tmp/`.

## Pictures

A `.keys` script in `shots/` drives the release binary in a pty:

```
# size 72x20 file=tests/fixtures/sample.rs
/counts<CR>
n
@snap p1-search
```

| Command | Result |
|---|---|
| `cargo xtask shot shots/p1-search.keys` | `target/shots/p1-search.svg` and `.png` |
| `cargo xtask gallery` | all scripts → `docs/screenshots/` and its `README.md` |

`rsvg-convert` (`brew install librsvg`) makes the PNG. Without it, `qlmanage` (part of macOS) does.
Each non-blank cell is one SVG `<text>` at its exact position, because the glyph width of the font
is not exactly one cell.

## Benchmarks

`cargo xtask bench` prints the binary size, the start-up time to the first frame (median of 20 pty
runs) and the peak memory for a 10 MB file. [benchmarks.md](benchmarks.md) keeps the results.
