# Walkthrough: a movement key (`w`)

This walkthrough follows one press of `w` in normal mode, from the byte on stdin to the bytes that
vibi writes back. `w` is a motion: it moves the cursor and does not change the text. Thus there is
no changeset and no history entry. [edit-key.md](edit-key.md) follows a key that changes text.

The start state: the text `hello world`, the cursor on the `h`, a screen of 32 × 5 cells.

```
before                                after
cursor: (4, 0) Block                  cursor: (10, 0) Block
  1 hello world                         1 hello world
  2 second line                         2 second line
    ~                                     ~
 NOR  [No Name]         1:1 50%        NOR  [No Name]         1:7 50%
```

These screens are the snapshots `tests/snapshots/p1_move_before.txt` and `p1_move_after.txt`,
from the test `w_screens_for_walkthrough`.

## The path

```mermaid
sequenceDiagram
  participant T as terminal
  participant I as input_loop
  participant D as Decoder
  participant A as App
  participant P as Pending
  participant M as move_cursors
  participant W as word::start
  participant R as render
  participant B as TerminalBackend
  T->>I: byte 0x77
  I->>D: feed([0x77])
  D-->>I: Key('w')
  I->>A: Event::Key('w')
  A->>P: push('w')
  P-->>A: Run(Motion(WordStart), count None)
  A->>M: execute → move_cursors
  M->>W: apply_motion → start(text, 0, false)
  W-->>M: 6
  M->>M: clamp_normal(6) = 6, want_col = None
  A->>R: prepare_frame, render
  R-->>A: frame + CursorState (10, 0)
  A->>B: draw(frame, prev, cursor)
  B->>T: 1 changed cell + cursor move
```

## Step by step

### 1. The byte arrives

`src/event.rs:input_loop` blocks in `src/term/sys.rs:poll_readable` on fd 0. The terminal is in raw
mode, so the key `w` arrives at once as one byte, `0x77`. `src/term/sys.rs:read_fd` reads it. It
reads fd 0 directly, without the buffer of `std::io::stdin()`, so `poll` always sees all input.

### 2. The decoder makes a key

`src/term/decode.rs:feed` appends the byte to its buffer and calls `parse`. The byte is not `ESC`
and not a control byte, so `parse_plain` calls `parse_utf8`. A byte below `0x80` is a complete
one-byte char. The result is `DecodedInput::Key(KeyEvent { code: Char('w'), mods: NONE })`.

The input thread turns it into `Event::Key` (`src/event.rs:from`) and sends it over the `mpsc`
channel.

### 3. The event loop receives it

`src/app.rs:run` gets the event with `recv`, and any other queued events with `try_iter`.
`src/app.rs:handle_event` sends a key to `handle_key`. The mode is `Normal`, so `normal_key` gives
the key to the pending-key machine.

### 4. The pending-key machine resolves it

`src/input/pending.rs:push` calls `step`:

1. The key is not `Esc`, and no char or register is pending.
2. `take_special` checks for a count digit or `"`. `w` is neither.
3. The key goes into `keys`. No operator is pending, so the lookup uses the normal map.
4. `src/input/keymap.rs:lookup` walks the trie: `w` is a leaf, `Action::Motion(WordStart { big:
   false })`.
5. `resolve_action` returns `Step::Run(Resolved { count: None, what: Resolution::Motion(…) })`.

`push` then resets `Pending` to idle. With `3w`, step 2 stores `count = 3` and returns `Wait`, and
the `w` that follows gives `count: Some(3)`.

### 5. The motion moves the cursor

`src/commands/mod.rs:execute` sends `Resolution::Motion` to
`src/commands/motions.rs:move_cursors`. For each cursor of the focused view:

1. `src/core/motion.rs:apply_motion` calls `repeat` with the count (1) and
   `src/core/motion/word.rs:start`.
2. `start(text, 0, false)`: the char at 0 is `h`, class `Word`. `skip_class` skips `hello` to
   position 5, the space. The loop skips the blank and stops at `w`, position 6.
3. The result is `MotionResult { pos: 6, kind: Exclusive, want_col: None }`. The kind matters only
   for an operator.
4. `src/core/position.rs:clamp_normal` keeps the cursor on a char. 6 is a char, so it stays 6.
5. `want_col` becomes `None`. The next `j` or `k` computes it from the new column.

Then `Cursors::normalize` sorts the cursors and removes duplicates. There is no changeset, so the
document and its history do not change.

### 6. Layout and scroll

After the batch of events, `src/app.rs:render` asks the backend for the screen size and calls
`src/editor/mod.rs:prepare_frame`. It gives the view all rows except the last, and
`src/editor/view.rs:scroll_to_cursor` checks that line 0 and display column 6 are visible, with
`scrolloff` lines around the cursor. Nothing scrolls here.

### 7. Render a frame

`src/ui/render.rs:render` fills a new `Surface` and draws the view with
`src/ui/editor_view.rs:render`: the gutter, the text lines, the tildes and the status line. The
status line (`src/ui/statusline.rs:render`) now shows `1:7`, from `position_text`. The cursor cell
is the gutter width (4) plus the display column (6): `(10, 0)`. In normal mode the shape is
`Block`.

### 8. Write only what changed

`src/term/backend.rs:draw` calls `frame_bytes`, and `push_cells` uses `src/ui/surface.rs:diff`.
Only one cell differs from the previous frame: the `1` before `:1` became a `7`. The bytes
(from the test `w_writes_only_the_changed_cells`, on a 24 × 3 screen):

| Bytes | Meaning |
|---|---|
| `ESC[?2026h` | Begin a synchronized update. |
| `ESC[?25l` | Hide the cursor. |
| `ESC[2;18H` | Go to the changed cell: row 2, column 18 (1-based). |
| `ESC[0;38;2;169;177;214;48;2;31;35;53m` | The status-line style: text and background colors. |
| `7` | The new digit. |
| `ESC[0m` | Reset the style. |
| `ESC[1;11H` | Go to the new cursor cell: row 1, column 11. |
| `ESC[2 q` | Block cursor. |
| `ESC[?25h` | Show the cursor. |
| `ESC[?2026l` | End the synchronized update. The terminal shows the frame. |

The text line `hello world` is not written again.

## Variations

| Keys | What changes in the path |
|---|---|
| `3w` | Step 4: `take_special` stores `count = 3`, then `w` resolves with `count: Some(3)`. Step 5: `repeat` runs `word::start` three times. |
| `j` | Step 5: `line::vertical` computes the display column of the cursor, stores it in `want_col`, and puts the cursor at the same display column on the next line. A tab or a wide char on the way does not move the cursor sideways. |
| `$` then `j` | `$` sets `want_col = usize::MAX`, so each `j` goes to the end of the next line. |
| `dw` | Step 4: `d` stores the operator and returns `Wait`. `w` resolves as `OperatorMotion(Delete, WordStart)`. Step 5 is the operator path, in [edit-key.md](edit-key.md). |
| `f,` then `;` | `f` returns `Wait` with `awaiting_char`. `,` completes `Motion::FindChar`. `move_cursors` stores the search in `Editor::last_find`, and `;` reads it from there. |
