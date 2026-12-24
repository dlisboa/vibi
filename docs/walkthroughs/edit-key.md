# Walkthrough: an edit key (`x`, then `cw…<Esc>`)

This walkthrough follows keys that change the text. It starts where
[movement-key.md](movement-key.md) leaves the shared path: after `Pending` resolves the keys. Read
that walkthrough first for the bytes, the decoder and the event loop.

Two examples:

1. `x`: one command, one changeset, one undo step.
2. `cwfoo<Esc>`: an operator that starts insert mode. The delete and all typed text are one undo
   step.

## 1. `x` on `abcd` with the cursor on `c`

![x on "abcd": the changeset Retain 2, Delete 1, Retain 1; the inverse; the history step](../diagrams/edit-x.svg)

```mermaid
sequenceDiagram
  participant P as Pending
  participant X as execute
  participant D as delete_char
  participant O as operate
  participant M as apply_motion
  participant R as run_operator
  participant Doc as Document::apply
  participant H as History
  P-->>X: Run(Command(delete_char), count None)
  X->>X: changes_text? check_modifiable
  X->>D: (command.run)(&mut Context)
  D->>O: operate(Delete, Motion::Right, None)
  O->>M: apply_motion(Right) from 2
  M-->>O: pos 3, Exclusive
  O->>O: motion_range → OpRange 2..3
  O->>R: run_operator(Delete, 2..3)
  R->>R: yank "c" → registers
  R->>Doc: apply(ChangeSet::from_edits(Edit::delete(2..3)))
  Doc->>H: begin_step (none open)
  Doc->>Doc: invert, apply to rope, map cursors
  Doc->>H: record(forward, inverse), end_step
  R->>R: cursor = clamp_normal(2)
```

### Step by step

1. **Resolve.** `src/input/pending.rs:push` finds `x` in the normal map: `Action::Command(&
   edit::delete_char)`. It returns `Step::Run` with `Resolution::Command`.
2. **Check the buffer.** `src/commands/modifiable.rs:changes_text` finds `delete_char` in `EDITS`.
   If the buffer is not modifiable (`Document::modifiable`: a help page, a read-only file or the
   server log), `Editor::check_modifiable` shows `Buffer is not modifiable`, sets `failed` (a macro
   stops), and `execute` returns. Nothing changes.
3. **Run the command.** `src/commands/mod.rs:execute` builds a `Context` (the editor, the count,
   the register, the char argument) and calls the command function. `delete_char` is declared with
   `command!` in `src/commands/edit.rs`. It is the vi short form `dl`: it calls
   `src/commands/operators.rs:operate` with `Operator::Delete` and `Motion::Right`.
4. **Compute the range.** `operate` runs `src/core/motion.rs:apply_motion` from the primary cursor.
   `l` from position 2 gives position 3, `Exclusive`. `src/core/op_range.rs:motion_range` turns it
   into `OpRange { start: 2, end: 3, linewise: false }`. On the last char of a line, `l` returns the
   position of the line ending, so `x` there still deletes the char. On an empty line, `l`
   fails, `operate` returns false, and nothing changes.
5. **Store the text.** `src/commands/operators.rs:run_operator` calls `yank_ranges` and stores
   `Yank { text: "c", linewise: false }` in `Editor::registers`.
6. **Build the changeset.** `src/commands/operators.rs:delete` gives `Edit::delete(2..3)` to
   `src/core/changeset.rs:from_edits`. That builds the changeset for the whole text: the ops
   `Retain 2 · Delete 1 · Retain 1`. `map_pos` gives the new start of each range, for the cursors.
7. **Apply it.** `src/editor/document.rs:apply_change` is the only function that changes text. It
   returns at once if the changeset has no insert and no delete:
   1. No history step is open, so it opens one for this change (`begin_step`).
   2. `src/core/changeset.rs:invert` computes the inverse from the old rope:
      `Retain 2 · Insert "c" · Retain 1`. The inverse needs the old rope, because it holds the
      deleted text.
   3. `src/core/changeset.rs:apply` walks the ops with one index and calls `Rope::remove(2..3)`.
      The rope updates the counts on the path to the root (see [rope.md](../rope.md) §4).
   4. `Cursors::map` moves every cursor through the changeset with `map_pos`.
   5. `src/core/history.rs:record` stores the pair, and `end_step` closes the step. The step
      becomes a new revision in the undo tree: a child of the current revision (see
      [rope.md](../rope.md) §7.1).
8. **Place the cursor.** `delete` sets the cursor to `clamp_normal(2)`: position 2, now the `d`.
   After `x` on the last char of a line, the clamp moves the cursor one char left.
8. **Draw.** The next frame differs in the text row and the status line (`[+]`). The backend
   writes those cells only.

### `u` after `x`

`edit::undo` calls `src/core/history.rs:undo`. It goes to the parent revision: it applies the
inverses of the step in reverse order (`Insert "c"` at 2), sets the `last_child` of the parent to
the revision of `x` (for `<C-r>`), and returns the cursors from before the step.
`set_history_cursors` clamps them and puts them in the view. `revision()` is again the revision of
the last save, so `[+]` goes away.

## 2. `cwfoo<Esc>`

```mermaid
sequenceDiagram
  participant P as Pending
  participant O as operate
  participant C as change
  participant H as History
  participant A as App
  P-->>O: Run(OperatorMotion(Change, WordStart))
  O->>O: on_word → change_word_range (ce)
  O->>C: run_operator(Change, range)
  C->>H: begin_session (stays open)
  C->>C: Document::apply(delete) — joins the open step
  C->>A: mode = Insert
  Note over A,H: each typed key: insert_text → Document::apply joins the same step
  A->>H: <Esc> → Editor::exit_insert → end_session
```

1. **Resolve.** `c` is `Action::Operator(Change)`, so `Pending` stores it and waits. `w` is found
   in the operator-pending map. The result is `Resolution::OperatorMotion(Change, WordStart)`.
2. **The `cw` rule.** `range_for` calls `on_word`: the char under the cursor is not white space, so
   `cw` acts like `ce`. `src/core/op_range.rs:change_word_range` computes the range to the end of the
   word. On the last char of a word, the range is only that char, because `ce` from there would go to
   the next word.
3. **Open the step.** `change` calls `begin_session` **before** the delete. A session keeps
   the step open until `<Esc>` (see [rope.md](../rope.md) §7). The delete then joins the open step
   (`Document::apply` opens its own step only when none is open).
4. **Delete and enter insert mode.** The range is deleted, the cursor goes to the start of the
   range, and `Editor::mode` becomes `Insert`. The step stays open.
5. **Type.** In insert mode, `src/app.rs:insert_key` looks up the key in the insert keymap. `f`,
   `o` and `o` are not bound there, so each one goes to `src/commands/insert.rs:insert_text`. It
   calls `edit_each`, which builds one `Edit` at each cursor and applies them as one changeset with
   `Document::apply_edits`. Each cursor maps with `Assoc::After`, so it ends after the typed char.
   The changeset joins the open step. `edit_each` also appends the text to the `InsertSession`, for
   a count such as `3ihi<Esc>`.
6. **`<Esc>`.** `src/app.rs:insert_key` calls `src/commands/insert.rs:finish_insert` (it repeats
   the typed text for a count), then `src/editor/mod.rs:exit_insert`. That calls `end_session` with
   the current cursors, moves each cursor one char left (as vi does), and returns to normal mode.
7. **One undo.** `u` now reverts the typed text and the delete together, because they are one step.

## Where the code is

| Step | Code |
|---|---|
| the command | `src/commands/edit.rs` (`delete_char` and the other short forms) |
| range | `src/commands/operators.rs:operate`, `src/core/op_range.rs:motion_range` |
| action | `src/commands/operators.rs:run_operator` |
| the only text change | `src/editor/document.rs:apply` |
| changesets | `src/core/changeset.rs:apply`, `src/core/changeset.rs:invert` |
| history | `src/core/history.rs:record`, `src/core/history.rs:undo` |
| leave insert mode | `src/editor/mod.rs:exit_insert` |
