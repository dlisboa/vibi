# Text model

This page is the short overview. [rope.md](rope.md) explains the rope and changesets in depth.

The text of a document is a `ropey::Rope`. A position is a **char index**: the number of `char`s
before that position, from the start of the document. `core` and `editor` use char indices only.
The code converts to other units only at the edges:

| Unit | Where vibi uses it | Module |
|---|---|---|
| char index | all positions in `core` and `editor` | — |
| grapheme cluster | `h`, `l`, `x`, `clamp_normal`, display width and rendering (ADR 0010) | `core::grapheme` |
| line and col (chars) | motions `j` `k`, the renderer, ex line numbers | `core::position` |
| display column (cells) | `want_col`, the renderer, block selections | `core::width` |
| bytes | file I/O, tree-sitter | ropey converts |
| UTF-16 units | LSP servers that do not support `utf-32` | `lsp::position` |

## 1. Positions

The text `"ab\ncd"` has 5 chars. Each char index is a position. The `\n` also has a position.

```
char index:   0    1    2     3    4    5
char:         a    b    \n    c    d    (end)
line, col:   0,0  0,1  0,2   1,0  1,1  1,2
```

`core::position` converts between the two forms:

- `char_to_pos(text, 4)` gives `Pos { line: 1, col: 1 }`.
- `pos_to_char(text, Pos { line: 0, col: 9 })` gives `2`. The column is clamped to the line
  length, without the line ending. The line is clamped to `last_line`.

### The last line

In the rope, the text `"a\nb\n"` has 3 lines. The third line is empty, and it starts after the
final `\n`. Vi does not show that line, and the cursor cannot go there. `last_line(text)` gives the
last line that vi shows:

| Text | `Rope::len_lines` | `last_line` |
|---|---|---|
| `""` | 1 | 0 |
| `"\n"` | 2 | 0 |
| `"a\nb"` | 2 | 1 |
| `"a\nb\n"` | 3 | 1 |
| `"\n\n"` | 3 | 1 |

### The parts of a line

`core::position` has one function for each part of a line. Use them instead of a new loop over the
line: they handle the last line, which can have no `\n`, and the empty text.

```
····fn main() {␊
│   │          ││
│   indent_end │next_line_start
│              line_end_char
Rope::line_to_char
```

| Function | Result |
|---|---|
| `visible_line(text, pos)` | the line of `pos`, clamped to `last_line` |
| `line_end_char(text, line)` | the index of the `\n`, or the end of the text |
| `next_line_start(text, line)` | the index after the `\n`, or the end of the text |
| `line_bounds(text, line)` | the char range of the line, without the `\n` |
| `line_len_no_eol(text, line)` | the length of that range |
| `line_text(text, line)` | that range as a `String` |
| `indent_end(text, line)` | the index after the indent (spaces and tabs) |
| `indent_text(text, line)` | the indent as a `String` |
| `first_non_blank(text, line)` | where `^` goes: `indent_end`, but on a char of the line |

`split_indent(s)` divides a `&str` at the same place as `indent_end`.

## 2. Line endings

In the rope, the text always uses LF. `core::line_ending` converts CRLF only at the file boundary:

```mermaid
flowchart LR
  disk1["file on disk<br/>a\r\nb\r\n"] -->|"detect → Crlf<br/>normalize_to_lf"| rope["rope<br/>a\nb\n"]
  rope -->|"apply(Crlf, …)"| disk2["file on disk<br/>a\r\nb\r\n"]
```

- `detect` examines the first 100 line breaks. The majority wins. A tie gives `Lf`.
- A lone `\r` (not before `\n`) stays in the text as an ordinary char, unless `.editorconfig` sets
  `end_of_line = cr` on a CR-only file.
- The `Document` stores the detected `LineEnding`, and `:w` uses `end_of_line` from `.editorconfig`
  or the detected value (`Lf`, `Crlf` or `Cr`).

## 3. Display width

A display column is a column on the screen, counted in cells. `core::width::char_width` gives the
width of one char:

| Char | Cells |
|---|---|
| ASCII and most letters | 1 |
| CJK, most emoji | 2 |
| control char, shown as `^X` | 2 |
| tab | from 1 to `tab_width`: to the next tab stop |
| combining mark | 0 (Phase 3 groups it with its base char) |

Example: the line `"\t日x"`, with `tab_width = 4`:

```
char col:      0          1      2
char:          \t         日     x
cells:       [ · · · · ][ 日  ][ x ]
display col:   0 1 2 3    4 5    6
```

- `display_col(text, 0, 2, 4)` gives `6`: the `x` starts at cell 6.
- `char_col_at_display(text, 0, 5, 4)` gives `1`. Cell 5 is the second half of `日`, so the result
  is the start of `日`. The result always rounds down to the start of a char.

`j` and `k` keep the cursor in the same display column, not the same char column. Thus the cursor
does not jump left or right on lines with tabs or wide chars (Task 1.4).
