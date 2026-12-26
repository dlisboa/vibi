# Registers

A register holds text from a yank or a delete. Name it with `"` before the
command: `"ayy` yanks the line into register `a`, `"ap` pastes it.

| Register | Holds |
|---|---|
| `""` | the unnamed register: the last yank or delete |
| `"a` - `"z` | your text; `"A` - `"Z` append to them |
| `"0` | the last yank |
| `"1` - `"9` | the last deletes of lines or more; `"1` is the newest |
| `"-` | the last small delete (less than a line) |
| `"_` | the black hole: the text goes nowhere |
| `"+`, `"*` | the macOS clipboard (`pbcopy`, `pbpaste`) |
| `"/` | the last search pattern (read only) |
| `":` | the last ex command (read only) |
| `".` | the last inserted text (read only) |

With `--headless` (|cli|), `"+` and `"*` are a private clipboard of that
run. The macOS clipboard does not change.

A yank at several cursors keeps one part per cursor; a paste with the same
number of cursors gives each cursor its part (|multicursor|).

`<C-r>{reg}` in insert mode inserts a register. |<Space>y| and |<Space>p|
use the clipboard. Macros are registers too (|macros|).
