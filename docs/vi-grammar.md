# The vi grammar

A vi command has this form:

```
["register] [count] operator [count] motion      d3w   "a2yy
            [count] motion                       3w    G
            [count] command                      x     p
```

This page describes the parts in vibi:

1. [Motions](#1-motions): where the cursor goes.
2. [Pending keys](#2-pending-keys): how keys become a command.
3. [Operators](#3-operators): how an operator uses a motion.
4. [Insert mode, scrolling and search](#4-insert-mode-scrolling-and-search).
5. [Visual modes](#5-visual-modes).
6. [Text objects](#6-text-objects).
7. [Registers, dot repeat and macros](#7-registers-dot-repeat-and-macros).
8. [More motions, marks, jumps and edits](#8-more-motions-marks-jumps-and-edits).

## 1. Motions

Code: `src/core/motion.rs` and its submodules `line.rs`, `word.rs` and `find.rs`.

A motion is a pure function:

```rust
pub fn apply_motion(text: &Rope, cursor: &Cursor, motion: Motion, count: Option<usize>, ctx: &MotionCtx)
    -> Option<MotionResult>
```

- `count` is `None` if the user typed no count. Most motions then use 1. `G`, `gg` and `%` act
  differently with and without a count, so the count is an `Option`.
- `MotionCtx` holds the editor state that some motions need: `tab_width` (for `j` and `k`) and
  `last_find` (for `;` and `,`).
- The result is `None` if the motion cannot move at all. Vi then does nothing, and a pending operator is cancelled. With a
  count, a motion goes as far as it can: `100j` near the end of the file goes to the last line.

### Motion kinds

A motion does two jobs. Alone, it moves the cursor. After an operator, it gives the other end of
the text that the operator uses. `MotionResult::kind` tells the operator how to use that end:

| Kind | The operator uses | Example: cursor on `b` of `abc def` |
|---|---|---|
| `Exclusive` | the chars from the cursor up to the result, without the result | `dw` deletes `bc ` |
| `Inclusive` | the chars from the cursor up to the result, with the result | `de` deletes `bc` |
| `Linewise` | all lines from the cursor line to the result line | `dj` deletes two whole lines |

Task 1.9 adds the vi special cases for operators, for example `cw` that acts as `ce`.

### Raw positions and `MotionCtx::clamp`

In normal mode the cursor is always on a char, never on a line ending. But `dl` on the last char
must delete it, and `dw` on the last word must delete to the end. Thus `l` and `w` can return
the position of a line ending or of the end of the text. The command that moves the cursor clamps
the result with `MotionCtx::clamp`. `j`, `k` and `$` clamp their result themselves, with the same
method.

`MotionCtx::visual` selects the clamp. It is false in normal mode and after an operator:
`position::clamp_normal` stops at the last char. It is true in a visual mode:
`position::clamp_visual` stops one place further, on the line ending (see
[The line break](#the-line-break)).

### The table

| Key | `Motion` | Kind | Notes |
|---|---|---|---|
| `h` | `Left` | Exclusive | Stops at column 0. Fails at column 0. |
| `l` | `Right` | Exclusive | Can return the line-ending position. Fails at the end of the line. |
| `j` | `Down` | Linewise | Keeps the display column (`want_col`). Fails on the last line. |
| `k` | `Up` | Linewise | As `j`. Fails on the first line. |
| `w` | `WordStart { big: false }` | Exclusive | Stops at empty lines. On the last word, goes to the end of the text. |
| `W` | `WordStart { big: true }` | Exclusive | A big word is a run of non-blank chars. |
| `e` | `WordEnd { big: false }` | Inclusive | Moves at least one char. Skips empty lines. |
| `E` | `WordEnd { big: true }` | Inclusive | |
| `b` | `WordBack { big: false }` | Exclusive | Stops at empty lines. Fails at the start of the text. |
| `B` | `WordBack { big: true }` | Exclusive | |
| `0` | `LineStart` | Exclusive | |
| `^` | `FirstNonBlank` | Exclusive | On a line of blanks: the last char. |
| `$` | `LineEnd` | Inclusive | With count N: N − 1 lines down. Sets `want_col` to `usize::MAX`. |
| `gg` | `FileStart` | Linewise | Line 1, or line N with a count. Goes to the first non-blank char. |
| `G` | `FileEnd` | Linewise | The last line, or line N with a count. Goes to the first non-blank char. |
| `f{c}` | `FindChar(CharSearch { forward: true, till: false })` | Inclusive | Current line only. |
| `t{c}` | `FindChar(… forward: true, till: true)` | Inclusive | One char before the match. |
| `F{c}` | `FindChar(… forward: false, till: false)` | Exclusive | Backward searches are exclusive, as in vi. |
| `T{c}` | `FindChar(… forward: false, till: true)` | Exclusive | One char after the match. |
| `;` | `RepeatFind { reverse: false }` | as the search | After `t`/`T`, skips an adjacent match. |
| `,` | `RepeatFind { reverse: true }` | as the search | The opposite direction. |
| `%` | `MatchPair` | Inclusive | The first `( ) [ ] { }` at or after the cursor on the line, then its match. |
| `N%` | `MatchPair` with a count | Linewise | The line at N percent of the file. |

### Words

`core::chars::char_class` puts each char in one class: `Space`, `Eol`, `Word` or `Punct`. A small
word is a run of `Word` chars or a run of `Punct` chars. For a big word, `Punct` is in the `Word`
class. `run_start` and `run_end` give the ends of a run. Examples with the cursor at `|`:

| Before | Key | After |
|---|---|---|
| `\|foo.bar` | `w` | `foo\|.bar` |
| `\|foo.bar baz` | `W` | `foo.bar \|baz` |
| `fo\|o⏎⏎bar` | `w` | `foo⏎\|⏎bar`: the empty line is a word |
| `fo\|o⏎⏎bar` | `e` | `foo⏎⏎ba\|r`: `e` skips the empty line |
| `foo b\|ar` | `w` | `foo bar\|`: the end of the text |

### Vertical motions and `want_col`

`j` and `k` keep a **display column**, not a char column. The first `j` or `k` stores the display
column of the cursor in `Cursor::want_col`. The next `j` or `k` uses the stored value. Thus a
short line between two long lines does not move the cursor to the left:

```
abc|d          want_col = 3
x|             line too short: the cursor goes to the last char, want_col stays 3
abc|d          back in column 3
```

A tab and a wide char use more than one cell. `char_col_at_display` rounds down to the start of a
char, so on `日本語` a display column of 3 puts the cursor on `本`. Each horizontal motion clears
`want_col`. `$` sets it to `usize::MAX`, so `j` after `$` goes to the end of each line.

### The test table

`tests/motions.rs` holds one table test for each motion. A case is the text with a `|` cursor,
the motion, the count, and the expected text:

```rust
case("fo|o\n\nbar", W, None, "foo\n|\nbar");
fails("|foo", B);
```

`empty_and_eof_edge_cases` runs each motion on `""`, `"\n"` and `"\n\n"`, with and without a count,
and checks that nothing panics.

## 2. Pending keys

Code: `src/input/pending.rs`, `src/input/keymap.rs`, `src/input/default_keys.rs`.

A vi command can take several keys: `"a2d3w`. `Pending` receives one key at a time and returns a
`Step`:

| `Step` | Meaning |
|---|---|
| `Wait` | The keys so far are a prefix. Wait for the next key. |
| `Run(Resolved)` | The keys form a complete command. |
| `Cancel` | The keys form no command. They are dropped. |

After `Run` or `Cancel`, `Pending` goes back to idle.

### Keymaps

Each mode has a `Keymap`: a trie of key sequences. A leaf holds an `Action`. A group holds the
keys that can follow a prefix, and a label for which-key (Phase 2).

```
normal map
├─ w ─── Motion(WordStart)        ├─ d ─── Operator(Delete)
├─ 0 ─── Motion(LineStart)        ├─ f ─── AwaitChar(Find { forward: true, till: false })
├─ <Esc> Command(collapse_cursors) └─ g    group "goto"
                                           └─ g ─── Motion(FileStart)
```

| `Action` | Example | What `Pending` does |
|---|---|---|
| `Motion(m)` | `w` | Run it. After an operator, run the operator with it. |
| `Operator(op)` | `d` | Store it and wait for a motion. Use the `operator_pending` map from now. |
| `AwaitChar(target)` | `f` | Wait for one more key, a plain char. |
| `Command(c)` | `<Esc>` | Run it. After an operator, cancel: vi has no `d` + `x`. |

Normal mode and operator-pending mode share the motion bindings (`bind_motions`). Text objects
(Phase 2) are bound only in the operator-pending and visual maps.

### The state machine

```mermaid
stateDiagram-v2
  [*] --> Idle
  Idle --> Count: digit 1-9
  Count --> Count: digit 0-9
  Idle --> Register: "
  Register --> Idle: char (stored)
  Idle --> OperatorPending: operator
  Count --> OperatorPending: operator
  OperatorPending --> OpCount: digit 1-9
  OpCount --> OpCount: digit 0-9
  Idle --> AwaitChar: f t F T
  OperatorPending --> AwaitChar: f t F T
  AwaitChar --> Run: plain char
  Idle --> Run: motion or command
  Count --> Run: motion or command
  OperatorPending --> Run: motion, or the same operator again (dd)
  OpCount --> Run: motion
  Run --> [*]
```

`Esc` cancels from every state but `Idle`. An unknown key cancels from every state.

### Rules

- **`0` is a digit or a motion.** At the start of a count, `0` is the motion `LineStart`. After a
  digit, it is a digit: `10j`.
- **Counts multiply.** The count before the operator and the count after it multiply: `2d3w` is
  the same as `d6w`. With no count at all, `Resolved::count` is `None`, which `G` needs.
- **Counts saturate** at `MAX_COUNT` (999 999). A larger typed count becomes 999 999. Then a
  command that repeats its work cannot use too much memory.
- **The same operator twice is linewise.** `dd`, `yy` and `cc` give `Resolution::OperatorLine`.
  `Pending` checks this when the operator-pending map has no match: if the keys are the keys of the
  pending operator, the result is linewise. This also works for two-key operators such as `gU`
  (Phase 2).
- **A register comes first.** `"a` is accepted only before a count and before an operator, as in vi.

### Trace: `2d3w`

| Key | State after the key | `Step` |
|---|---|---|
| `2` | `count = 2` | `Wait` |
| `d` | `operator = Delete`, `op_keys = [d]` | `Wait` |
| `3` | `op_count = 3` | `Wait` |
| `w` | lookup in `operator_pending`: `Motion(WordStart)` | `Run(Resolved { count: Some(6), what: OperatorMotion(Delete, WordStart) })` |

### Trace: `dd`

| Key | State after the key | `Step` |
|---|---|---|
| `d` | `operator = Delete`, `op_keys = [d]` | `Wait` |
| `d` | `operator_pending` has no `d`. The normal map gives `Operator(Delete)`, and `[d] == op_keys`. | `Run(… OperatorLine(Delete))` |

`commands::execute` then runs the result: a motion moves the cursors
(`commands::motions::move_cursors`), and an operator changes the text (§3). The walkthrough
[movement-key.md](walkthroughs/movement-key.md) follows one key through all of it.

## 3. Operators

Code: `src/core/op_range.rs`, `src/commands/operators.rs`, `src/commands/edit.rs`,
`src/editor/register.rs`.

An operator runs in two steps:

1. **Range.** `op_range::motion_range` turns the cursor position and a `MotionResult` into an
   `OpRange { start, end, linewise }`. The vi special cases are all in this step. A text object gives
   an `OpRange` directly (`textobject::select`).
2. **Action.** `run_operator` stores the text in the register, then yanks, deletes or changes the
   range.

| Operator | Action | Cursor after |
|---|---|---|
| `y` | Store the text. | The start of the range. For lines that start on the cursor line, the cursor stays. |
| `d` | Store and delete. A linewise delete of the last line also deletes the line break before it. | Charwise: the start, clamped to a char. Linewise: the first non-blank char. |
| `c` | Store, delete and enter insert mode, in **one undo step** with the typed text. A linewise change keeps the indent of the first line. | The start of the range, in insert mode. |

### Ranges for each motion kind

The examples use `abc def` with the cursor on `b`:

| Kind | Range | Example |
|---|---|---|
| Exclusive | `[min, max)` | `dw`: `b` to before `d`. Deletes `bc `. |
| Inclusive | `[min, max + 1)` | `de`: `b` to `c` with `c`. Deletes `bc`. |
| Linewise | from the start of the first line to after the line break of the last line | `dj`: two whole lines. |

### Special cases

| Case | Rule | Example (cursor at `\|`) |
|---|---|---|
| `cw` is `ce` | On a non-blank char, `cw` changes to the end of the word, not to the next word. On the last char of a word, it changes only that char. | `foo \|bar baz` + `cw` → `foo \| baz` |
| `dw` at the end of a line | If `w` goes to the first word of a later line (after its indent), the range stops at the end of the line before it. | `foo \|bar⏎baz` + `dw` → `foo\| ⏎baz` |
| Exclusive end at column 0 | For other exclusive motions, an end at column 0 of a later line moves to the end of the line before it. If the start is at or before the first non-blank char, the range becomes linewise (`:h exclusive-linewise`). | |
| Last line, linewise | `dd` on the last line also deletes the line break before it, so no empty line stays. | `a⏎\|b` + `dd` → `\|a` |
| A failed motion | The operator is cancelled. Nothing changes. | `dfz` without a `z` |
| `e` with no word after | `e` cannot move from the last char of the text, but `de`, `ye` and `ce` take that char. | `ab\|c` + `de` → `a\|b` |
| A line count on the last line | `2dd`, `2yy`, `2>>` and the other doubled operators fail on the last line. | `a⏎\|b` + `2dd` changes nothing |

### Short forms

`src/commands/edit.rs` defines the vi short forms with the same functions:

| Key | Same as | Key | Same as |
|---|---|---|---|
| `x` | `dl` | `X` | `dh` |
| `D` | `d$` | `C` | `c$` |
| `Y` | `yy` | | |

`s` is not the vi substitute key. It is the surround operator (`saw)`, see [surround.md](surround.md)); use `cl` to substitute.

Other edit commands: `r{c}` (replace count chars, fails if the line is too short), `p` and `P`
(paste after or before; whole lines go below or above the line; after a paste of chars, the cursor
is on the last char, or on the first one if the text has a line break), `J` (join with one space; no
space before `)`, after a space, or if one of the two lines is empty), `u` and `<C-r>` (undo and redo, with a
count).

### Registers

Phase 1 has only the unnamed register. A yank, a delete and a change all store their text there.
A linewise yank always ends with `\n`, so `p` knows to paste below the line. Phase 2 adds the
named, numbered, black-hole and clipboard registers.

[walkthroughs/edit-key.md](walkthroughs/edit-key.md) follows `x` and `cw` through the code.

## 4. Insert mode, scrolling and search

### Insert mode

Code: `src/commands/insert.rs`, `src/app.rs:insert_key`.

| Entry | Cursor | Entry | Cursor |
|---|---|---|---|
| `i` | stays | `a` | one char right (not on an empty line) |
| `I` | first non-blank char | `A` | end of the line |
| `o` | new line below, with block auto-indent or comment prefix | `O` | new line above, with block auto-indent or comment prefix |

Each entry calls `begin_insert`: it opens a history step and starts an `InsertSession`. In insert
mode, `insert_key` looks up the key in the insert keymap. A bound key runs its command. Any other
plain key is typed with `insert_text`. All edits use `edit_each`: one `Edit` for each cursor, one
changeset, so typing at several cursors (Phase 2C) needs no new code.

| Key | Action |
|---|---|
| `<CR>` | Line break with block auto-indent, bracket-pair expansion (`{\|}`) and comment continuation (`//`, `///`, `//!`, `#`, `--`, `/* */`). A second `<CR>` strips an empty continued comment. |
| `<BS>`, `<C-h>` | Delete the char before. At column 0, join with the line above. |
| `<Del>` | Delete the char under the cursor. |
| `<Tab>` | Spaces to the next tab stop (`expand_tab`), else a tab. |
| `<C-w>` | Delete the blanks and the word before the cursor. At column 0, the line break. |
| `<C-u>` | Delete from the start of the line to the cursor. |
| arrows, `<Home>`, `<End>` | Move. The cursor can be at the end of the line. |
| `<Esc>` | `finish_insert` repeats the typed text for a count (`3ihi<Esc>` → `hihihi`). Then `exit_insert` ends the history session (one step) and moves the cursor one char left. |

A bracketed paste (`Event::Paste`) is one change: in insert mode it is typed as one string; in
normal mode it is inserted before the cursor.

### Scrolling

Code: `src/commands/scroll.rs`.

| Key | View | Cursor |
|---|---|---|
| `<C-d>` / `<C-u>` | half a screen (or count lines) down / up | moves the same number of lines |
| `<C-f>` / `<C-b>` | one screen minus two lines | moves the same number of lines |
| `<C-e>` / `<C-y>` | count lines | stays, if it is still in view |
| `zz` / `zt` / `zb` | the cursor line in the middle / at the top / at the bottom | stays |

A scroll command moves the view first. Then `keep_cursor_in_band` moves the cursor into the visible
rows, with `scrolloff` rows of margin. The order matters: if the cursor stayed outside the view,
`Editor::prepare_frame` would scroll the view back to the cursor before the next frame.

### Search

Code: `src/core/search.rs`, `src/commands/search.rs`, `src/commands/cmdline.rs`.

Search uses regular expressions (ADR [0006](adr/0006-regex-crate-for-search.md)): the syntax of the
`regex` crate, plus `\<` and `\>` for word boundaries, `\c` and `\C` to force the case, and
smartcase (a pattern with no upper-case letter ignores case). `core::search::Pattern` compiles a
pattern once; `SearchState` keeps it for `n`, `N` and the highlight. An invalid pattern gives
`E383`. A match never crosses a line break. `/` and `?` are `Action::Search` in
the keymap. `Pending` resolves them to `Resolution::Search`, and `App` opens the command line. If an
operator was pending (`d/foo`), `App` keeps it in `search_wait` until `<CR>`.

On `<CR>`, `search::submit` stores the `SearchState` (needle and direction):

- With an operator, it runs the operator with `Motion::SearchNext`, an exclusive motion to the next
  match. `d/thr<CR>` on `one two three` deletes `one two `.
- Without an operator, `jump` moves the cursor to the next match and sets the message.

| Message | When |
|---|---|
| `search hit BOTTOM, continuing at TOP` | A `/` search wrapped. |
| `search hit TOP, continuing at BOTTOM` | A `?` search wrapped. |
| `E486: Pattern not found: foo` | No match in the file. |
| `E35: No previous regular expression` | `n` before any search. |

`n` repeats the search in the same direction, and `N` in the opposite direction. Matches in the
visible lines get the `search_match` style. The highlight is drawn after the cursor line, so a match
on the cursor line stays visible.

The command line (`cmdline.rs`) supports typing, `<BS>` (on an empty line it cancels), `<C-u>`,
`<Left>`, `<Right>`, `<Esc>` and `<CR>`. `:` opens it for ex commands (Task 1.11).

## 5. Visual modes

Code: `src/core/selection.rs`, `src/commands/visual.rs`.

`v`, `V` and `<C-v>` set `Cursor::anchor` to the cursor position and switch to
`Mode::Visual(VisualKind)`. The same key again ends the mode; another of the three keys switches
the kind and keeps the anchor. In a visual mode, `Pending` uses the visual keymap: the motions are
the same as in normal mode and move the head (`Cursor::pos`), and an operator key acts at once on
the selection.

`visual::exit` ends every visual mode. It stores the selection for `gv` and the marks `<` and `>`,
then it clamps each cursor to a char, because a cursor in normal mode is never on a line break
(`position::clamp_normal`).

### What a selection covers

`core::selection::selection_spans` turns a cursor into spans of chars:

| Kind | Spans |
|---|---|
| `Char` | one span from the anchor to the head, both included, but not the last line break of the text |
| `Line` | one span of whole lines, with the line break of the last line |
| `Block` | one span on each line, between two **display** columns |

A block uses display columns, so it is a rectangle on the screen also with tabs and wide chars.
Its right edge is the far edge of the char under the head or the anchor. After `$`
(`want_col == usize::MAX`), the block goes to the end of each line. A line with no text in the block
has no span.

The UI uses the same function to draw the selection with the `selection` style, so the screen
always shows the text that an operator changes.

### The line break

In a visual mode the cursor can go one place past the last char of a line, to the line break. `l`,
`$`, `N|`, `j` and `k` to a shorter line, and a mouse drag go there. A charwise operator then takes
the line break too, as in Vim:

| Text | Keys | Result |
|---|---|---|
| `ab⏎cd⏎` | `v$d`, `vlld` | `cd⏎` |
| `ab⏎cd⏎` | `v$hd`, `vld` | `⏎cd⏎` |
| `ab⏎cd⏎` | `$vld` | `acd⏎` |
| `ab⏎cd⏎` | `jv$d` | `ab⏎⏎` |

- `d$` does not take the line break. The motion is not in a visual mode.
- The last line break of the text stays (`jv$d` in the table), so the last line does not go away. If
  the last line is empty, its line break is all that it has, and `vd` removes the line.
- The line break gets a `selection` cell after the last char when the selection ends on it, so that
  `v$` and `v$h` look different (`editor_view::draw_selection`). A line in the middle of the
  selection does not get this cell. An empty line always gets it.
- In a block, the cursor on the line break makes the block one column wider. This has an effect only
  on longer lines, because a block never takes a line break.
- `S)` leaves the line break outside: `v$S)` gives `(ab)⏎`. `<C-n>` leaves it out too, because a
  match cannot contain a line break.

### Keys

| Key | Action |
|---|---|
| `d` `x` `<Del>` | delete |
| `y` | yank |
| `c` | change: delete, then insert. For a block, insert on each line. |
| `s{c}` `S{c}` | surround: add the delimiters of `c` around the selection, then go back to normal mode (see [surround.md](surround.md)) |
| `u` `U` `~` | lowercase, uppercase, toggle case |
| `r{c}` | replace each char (not the line breaks) with `c` |
| `J` | join the selected lines |
| `gc` | toggle line comments on all selected lines (charwise, linewise, blockwise) |
| `p` `P` | replace the selection with the register; the old text goes to the register (see below) |
| `o` | go to the other end of the selection |
| `I` `A` | block only: insert before or after the block on each line |
| `<Esc>` | end the mode |
| `gv` (normal mode) | select the last selection again |

Char and line selections run the operator with `operators::run_operator`, so `d`, `y` and `c` follow
the same rules as with a motion (for example, a linewise delete of the last line also deletes the
line break before it). A block operator edits all spans in one changeset.

### Paste over a selection (`p`)

Code: `src/commands/visual_paste.rs`.

The selection and the yank each have a kind. If the kinds differ, the new text gets line breaks, so
whole lines stay whole. Example: `foo` is in the register, and the selection is in the line `bar`.

| Selection | Yank | Rule | Example |
|---|---|---|---|
| chars | chars | the text replaces the chars | `viwp`: `foo` |
| chars | lines | the lines split the line | `yy`, then `vp` on `a`: `b`, `foo`, `r` |
| lines | chars | the text becomes a line | `yiw`, then `Vp`: `foo` |
| lines | lines | the lines replace the lines | `yy`, then `Vp`: `foo` |
| block | chars | each row of the block gets the text (`block_rows`) | `yiw`, then `<C-v>jp`: `fooar` and the same on the line below |
| block | lines | the block goes away, and the lines go below it | `yy`, then `<C-v>jp` |

- A count repeats the text, or the lines.
- A last line without a line break still has none after the paste.
- The old text keeps its kind in the register: after `Vp`, `p` puts the old line below.
- With several cursors, each selection gets its own part of the yank (see
  [multicursor.md](multicursor.md#registers)). A block uses the primary cursor only.
- A block yank has one line for each line of the block, empty if the block has no text there.
- The text of a block is chars with line breaks in the register (see
  [known-issues.md](known-issues.md)). Over a block, it goes on the first row only.
- `P` is the same as `p`. In Vim, `P` does not change the register.

### The last selection (`gv`)

Code: `src/editor/last_visual.rs`.

The end of a visual mode stores the selection of the primary cursor in `Document::last_visual`. Each
buffer thus has its own. As in Vim, an end of the selection is a line and a column. The line follows
the edits above it, and an undo restores it. The column does not change. If the line is now shorter,
the end is at the end of the line. If all the lines of the selection are deleted and no line follows
them, `gv` does nothing. `:e!` keeps the line numbers. The selection also has the `want_col` of the
head: a block made with `$` still goes to the end of each line, and `j` goes on in the same column.

The marks `<` and `>` are not a part of this. They are positions in the text, as the other marks
(see §8). They stay on the lines of the selection too, but a change in the line moves their column.

### Block insert with several cursors

Block `I` and `A` do not wait for `<Esc>` to copy the text, as Vim does. They put one cursor on each
line and start insert mode. Insert mode types at each cursor (see §4), so the text appears on all
lines while you type. `<Esc>` keeps only the top cursor. The whole insert is one undo step.

Block `c` deletes the block first, then does the same with one cursor where the block was on each
line. `edit_spans` returns these positions in the new text: each line starts earlier by the
chars that the delete took from the lines above. The delete and the insert are one undo step.

A short line can have no text in the block. The commands differ there:

| Line | `I` and `c` | `A` |
|---|---|---|
| ends before the left edge | no cursor | a cursor at its end |
| ends at the left edge | a cursor at its end | a cursor at its end |
| ends inside the block | a cursor at the left edge | a cursor at its end |

`core::selection::block_rows` gives the lines for `I` and `c`. The spans of the selection are the rows
that have text. Example: `<C-v>c` on an empty line has a row but no span, so there is nothing to
delete, the register keeps its text, and insert mode starts.

## 6. Text objects

Code: `src/core/textobject.rs`. The scan for the partner of a bracket is in `src/core/bracket.rs`:
the text objects, `%`, the auto pairs and the indent rules use it.

A text object is a region around the cursor. In the keymaps it is an `Action::TextObject { obj,
inner }` under `i` (inner) and `a` (around), in the operator-pending and visual maps only. `Pending`
resolves it to `Resolution::OperatorObject` after an operator (`diw`) or to
`Resolution::SelectObject` in visual mode (`vi"`). `core::textobject::select` computes the range.

| Keys | Object | Inner | Around |
|---|---|---|---|
| `iw` `aw` | word | the run of same-class chars | plus trailing blanks; at the end of a line, plus leading blanks, but not the indent |
| `iW` `aW` | WORD | as `w`, with punctuation in the word | |
| `is` `as` | sentence | to and with `.` `!` `?` | plus trailing blanks |
| `ip` `ap` | paragraph (**linewise**) | the block of non-blank (or blank) lines | plus the blank lines after it |
| `i(` `ib` `a(` … | `( )` | between the pair | with the pair |
| `i[` `i{` `iB` `i<` | `[ ]` `{ }` `< >` | as `(` | |
| `i"` `i'` `` i` `` | quotes, on one line | between the quotes | with the quotes and trailing blanks |
| `it` `at` | tag pair | between `<x>` and `</x>` | with the tags |

Rules:

- **Counts.** `d3iw` deletes three runs (a word, the blanks, a word). `d2i(` uses the second pair
  out. `d2it` uses the second tag pair out.
- **Counts of `aw`.** Each step takes a word with the blanks after it, or blanks with the word after
  them. The char at the start of the step decides. From the first blank of `␠␠foo␠␠bar␠␠baz`,
  `d2aw` thus deletes `␠␠foo␠␠bar`. The count stops at the end of the line.
- **Search ahead.** If the cursor is not inside a pair or a pair of quotes, the object is the first
  one after the cursor on the line, as in Vim 9: `ci(` on `|foo(bar)` changes `bar`.
- **Multi-line pairs.** If `(` is the last char on its line and `)` has only blanks before it, `i(`
  covers the whole lines between them. `di(` then leaves `(` and `)` on their own lines.
- **Quotes.** Quotes pair up from the left of the line. An escaped quote (`\"`) is skipped.
- **Visual mode.** A text object sets the selection. A paragraph switches to linewise visual mode.

## 7. Registers, dot repeat and macros

### Registers

Code: `src/editor/register.rs`.

`"x` before a command names its register. `Pending` stores it in `Resolved::register`, and
`commands::execute` puts it in `Editor::register` while the command runs. The operators read it
there, so `"ayiw`, `"_dd` and visual `"by` work without a register parameter in each function.

| Register | Written by | Notes |
|---|---|---|
| `""` | every yank, delete and change | `p` without a register reads it |
| `"0` | yanks without a register | a delete does not change it, so `"0p` pastes the last yank |
| `"1`–`"9` | deletes and changes of one line or more | each new one shifts the others up |
| `"-` | deletes and changes inside one line | |
| `"a`–`"z` | `"ay…` | `"Ay…` appends; a linewise part makes the result linewise |
| `"_` | — | the black hole: the text goes nowhere, `""` does not change |
| `"+` `"*` | `pbcopy` | read with `pbpaste`; text that ends with `\n` is linewise. In a test and `--headless`, a private slot |
| `".` `":` `"/` | the last insert, ex command, search | read-only |

### Dot repeat

Code: `src/app/repeat.rs`.

After each normal-mode command, `App::run_resolved` compares `Document::edits_run` before and after
the command:

1. If the command started insert mode, it keeps the `Resolved` command and then every key of the
   insert session up to `<Esc>`.
2. Else, if an edit ran, it keeps the `Resolved` command alone. The history revision cannot tell
   this: `rx` on an `x` makes no revision (see [rope.md](rope.md) §7), but `.` repeats it.
3. Motions, `u`, `<C-r>`, visual-mode commands and the replay itself are not kept.

`.` runs the kept command with `commands::execute`, with the new count if one is typed, then types
the kept insert keys through `handle_key`. The command is kept in its resolved form, not as raw
keys, because a new count must replace the whole old count: `d3w` then `2.` is `d2w`. With raw keys,
`2.` would replay `2d3w` and delete six words.

| Keys | Repeats |
|---|---|
| `dw` `.` | `dw` |
| `2x` `.` / `3.` | `2x` / `3x` |
| `ciwbar<Esc>` `.` | `ciw` and the typed `bar` |
| `ox<Esc>` `.` | `o`, `x`, `<Esc>` |

### Macros

`q{a-z}` sets `Editor::recording`. While it is set, `App::record_key` appends each raw key, in key
notation, to the recording. `q` in normal mode, with no pending keys, ends it and stores the text in
the register (`Registers::set_named`, which does not change `""`). The status line shows
`recording @a`.

`@{r}` parses the register text with `parse_keys` and sends each key through `handle_key`, so a macro
runs exactly as typed keys run. `App::play_macro` clears `Editor::failed` before each key and checks
it after: a motion or an operator that fails sets it, and then the macro and the rest of its count
stop. `@@` plays the last played register. `@:` runs the last ex command line again. Macros that call
macros stop at a depth of 50.

## 8. More motions, marks, jumps and edits

### Motions

| Key | Motion | Kind | Notes |
|---|---|---|---|
| `}` `{` | `ParagraphForward`, `ParagraphBack` | Exclusive | The next or previous empty line. `d}` on a paragraph is linewise, by the exclusive rule. |
| `)` `(` | `SentenceForward`, `SentenceBack` | Exclusive | A sentence ends at `.` `!` `?` and a blank. |
| `H` `M` `L` | `ScreenTop`, `ScreenMiddle`, `ScreenBottom` | Linewise | `H` and `L` keep `scrolloff` lines from the edge, except at the start and end of the file. |
| `ge` `gE` | `WordEndBack` | Inclusive | The end of the previous word. |
| `g_` | `LastNonBlank` | Inclusive | |
| `N\|` | `Column` | Exclusive | Column N of the line. |
| `'x` `` `x `` | `Mark` | Linewise / Exclusive | The line of a mark, or its exact position. |

`H`, `M` and `L` need the view. `MotionInputs::of` scrolls the view to the cursor first
(`Editor::scroll_focused`): the view otherwise scrolls only before the next frame, and `20GH` in one
batch of keys would use the old view.

### Marks

Code: `src/editor/marks.rs`.

`m{a-z}` and `m{A-Z}` set a mark in `Document::marks`. Every edit maps the marks
(`Document::apply`) with `Change::map_mark`, so a mark stays on its line and at its text (see
[rope.md](rope.md#marks-change)):

| Edit | The mark |
|---|---|
| `:e!` reads the file again | keeps its line number and column |
| lines are added or deleted above (`O`, `P`, `dd`) | moves with its line |
| its line is moved (`:m`) | moves with its line |
| its text is replaced by a text of the same length (`VjU`, `r`, `~`) | keeps its place |
| text is added before it in the line | stays at its text; in Vim, it keeps its column |
| `:!` filters its line | stays on its line number |
| its line is deleted | goes to the next line; in Vim, the mark is removed |
| undo and redo | is again where it was at that revision (`editor::noted`) |

A line break that is typed at the start of the line moves the whole line down, and the mark goes with
it. In Vim, the mark stays on the new empty line.

Special marks:

| Mark | Set by |
|---|---|
| `'` (also `` ` ``) | `Editor::push_jump`, before each jump: `''` goes back |
| `.` | `Document::apply`: the first changed position of the last change |
| `<` `>` | `visual::exit`: the start and the end of the last selection |

A missing mark gives `E20: Mark not set`, and an operator with it is cancelled.

### Jumplist

The code is in `src/editor/jumplist.rs` (the list) and `src/commands/marks.rs` (`<C-o>`, `<C-i>`).
All jumps record the old place through `Editor::record_jump`. There are two ways to call it:

| Call | Callers |
|---|---|
| `Editor::push_jump`: record the place now, before the motion | a jump motion (`Motion::is_jump`: `G`, `gg`, `%`, `{`, `}`, `(`, `)`, `H`, `M`, `L`, marks, search matches), `:N`, `n`, `N`, `*`, `#`, `]f`, `]d` |
| `Editor::with_jump(f)`: run `f`, then record the old place if the cursor is on another line or in another buffer | `:e`, `:enew`, `:b`, `:bn`, `:bp`, `<C-^>`, `:e#`, the accept of a picker (files, buffers, recent files, symbols, grep, locations), `gd` and `]q` (`jump_to_item`), `:lsp-log`, `:help`, `<C-]>` |

Thus `:e` on the current file is not a jump. `:args` and the files of the command line are not
jumps: they open before the first place.

A `Jump` names its document (`DocId`), its char position and, for a help page, its help file
(`Document::help_path`). Each `:help` and `<C-]>` makes a new help document and drops the old one,
so `Editor::jump_doc` finds an entry by its `DocId`, or else by a help document of the same file.
If no document is open for a help entry, `<C-o>` renders the page again (`help::show_page`).

| Rule | Behavior |
|---|---|
| New entry | It goes at the end; the entries after `jump_index` stay (vim, not `jumpoptions=stack`) |
| Same line | If the last entry is on the same line of the same buffer, the new entry replaces it |
| Size | `JUMPLIST_MAX` (100) entries; the oldest go first |
| Edits | `Editor::sync_views` maps the positions through the change log of their document. With `Change::map_mark`, an entry stays on its line, as a mark does. An entry skips the changes that were in the log when it was made (`Jump::logged`): one event can edit and then jump (`@q`) |
| First `<C-o>` | It records the current place, so that `<C-i>` can come back to it |
| Other buffer | Go to the window that shows it; else show it in the focused window |
| Deleted buffer | `<C-o>` and `<C-i>` skip the entry |

vim removes each older entry for the same line, not only the last one. vibi does not, so that `G`
`gg` `<C-o>` `<C-o>` goes back to the start of the file. The list is global, not one list for each
window as in vim. Thus `<C-o>` in a help window can go back to the file window.

### Edits

| Key | Action |
|---|---|
| `~` | Toggle the case of count chars and move right. |
| `g~` `gu` `gU` | Case operators. `g~~`, `guu`, `gUU` (and `g~g~` …) act on lines: for a two-key operator, its last key repeated also means "whole lines". |
| `>` `<` | Indent operators, always linewise. `>>` and `<<` act on lines. One level is `tab_width` spaces (`expand_tab`) or a tab. Empty lines stay empty. |
| `=` | Reindent operator. With a language server that can format a range, it formats the lines (`textDocument/rangeFormatting`). Else `editor::indent::reindent` indents each line from the indent query, or by bracket rules ([syntax.md](syntax.md#indent)). |
| `gq` | Format operator (`gq{motion}`, `gqq`, visual `gq`). With a language server that can format a range, it formats the lines. Else it reflows prose, comments, blockquotes and lists to `text_width` (or 80) via `src/core/reflow.rs:reflow_text`. |
| `gJ` | Join without changing spaces or indent. |
| `gcc` | Toggle line comments on `count` lines with the language at the lines (`editor::embedded`, `core::comment`). It strips doc-comment tokens (`///`, `//!`, `---`), keeps the common indent, skips blank lines, and uses one undo step. |
| `R` | Replace mode: typed chars overwrite; at the end of a line they are added. `<BS>` restores the overwritten char. One undo step. |
| `<C-a>` `<C-x>` | Add or subtract the count to the number at or after the cursor: decimal (with `-`) or hex (`0x`). |
| `gi` | Insert where the last insert ended. |
| `ga` | Show the code of the char under the cursor. |
| `*` `#` | Search forward or backward for the whole word under the cursor, case-sensitive. |
| insert `<C-r>{r}` | Insert the text of register `r`. |
| insert `<C-o>` | Run one normal-mode command, then return to insert mode. |

### Incremental search

While a `/` or `?` pattern is typed, `search::preview` puts the cursor on the first match from the
start position and highlights all matches (`Editor::search_preview`). The view follows. `<Esc>`
restores the cursors and the scroll position (`App::restore_search_origin`). `<CR>` restores them
too, then runs the search from the start position. `:noh` hides the highlight until the next search.
