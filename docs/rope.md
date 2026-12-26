# The rope and changesets

This page explains how vibi stores text and how it changes text. Two types do all of the work:

- `ropey::Rope` holds the text of one document.
- `core::changeset::ChangeSet` describes one edit to that text.

All edits in vibi go through a `ChangeSet`. No code calls `Rope::insert` or `Rope::remove`
directly, except `ChangeSet::apply`.

Contents:

1. [Why a rope](#1-why-a-rope)
2. [How ropey builds the tree](#2-how-ropey-builds-the-tree)
3. [How a lookup works](#3-how-a-lookup-works)
4. [How an insert works](#4-how-an-insert-works)
5. [Char indices and the other units](#5-char-indices-and-the-other-units)
6. [Changesets](#6-changesets)
7. [Undo history](#7-undo-history)

## 1. Why a rope

An editor does three things all the time: it inserts and deletes text near the cursors, it finds
the start of a line (to draw the screen and to move `j` and `k`), and it converts between units
(chars, bytes, UTF-16 for LSP). The table compares three common structures for a file of n chars.

| Operation | `String` | Gap buffer | Rope |
|---|---|---|---|
| Insert or delete at the cursor | O(n) | O(1), amortized | O(log n) |
| Insert or delete far from the last edit | O(n) | O(distance) to move the gap | O(log n) |
| Edit at several cursors far apart | O(n) per cursor | O(n) gap moves | O(log n) per cursor |
| Line number → char index | O(n), or a line index to maintain | O(n), or a line index to maintain | O(log n), built in |
| Char index → byte or UTF-16 offset | O(n) | O(n) | O(log n), built in |
| Clone (for example, for a snapshot) | O(n) | O(n) | O(1): nodes are shared |
| Memory overhead | none | the gap | about 1 KB nodes, small overhead |

vibi has native multiple cursors and an LSP client, so the rope is the correct choice. Helix makes
the same choice. ADR [0001](adr/0001-rope-with-ropey.md) records the decision.

## 2. How ropey builds the tree

![A rope for "one↵two↵three↵four↵" with a root, two internal nodes and four leaves](diagrams/rope-tree.svg)

A ropey `Rope` is a balanced tree, similar to a B-tree:

- A **leaf** holds a chunk of the text as a small UTF-8 string. On a 64-bit build, a node uses
  about 1 KB, so a leaf holds up to about 990 bytes. Ropey never splits a char across two leaves.
- An **internal node** holds up to 24 children (64-bit build). For each child, the node stores a
  **slot** with the totals of that child's subtree: bytes, chars, UTF-16 surrogates and line
  breaks. The diagram shows only chars and line breaks.
- All leaves are at the same depth. Ropey splits and merges nodes to keep the tree balanced, so
  the depth is O(log n). A 10 MB file has a depth of about 4.
- Nodes are in `Arc`s. A clone of a rope copies one pointer, and the two ropes share all nodes.
  An edit copies only the nodes on one path (copy-on-write).

The diagrams on this page use tiny leaves (about 6 chars) so the tree fits on the page. The rules
are the same for real leaves.

### Line breaks

vibi builds ropey without its default `cr_lines` and `unicode_lines` features. Thus only `\n` is a
line break. A lone `\r`, U+0085 and U+2028 are ordinary chars, as in vi. CRLF files are converted to
LF when vibi reads them (see [text-model.md](text-model.md) §2), so the rope never holds `\r\n`.

In the rope, a text that ends with `\n` has one more line, which is empty. `Rope::len_lines`
counts it. Vi does not show it. `core::position::last_line` gives the last line that vi shows.

## 3. How a lookup works

![The path of char_to_line(15) through the tree: root slot 1, B slot 0, leaf "ee↵fo"](diagrams/rope-lookup.svg)

A lookup is a walk from the root to one leaf. At each internal node, scan the slots from left to
right. Add the totals of each slot that you skip. Go into the slot that holds the target. In the
leaf, scan the chunk.

The example finds the line of char 15:

1. At the root, slot 0 has 11 chars. 15 ≥ 11, so skip slot 0. Add 11 chars and 2 line breaks.
2. At node B, the target is 15 − 11 = 4. Slot 0 has 5 chars. 4 < 5, so go into slot 0.
3. In the leaf `"ee↵fo"`, count the line breaks before offset 4. There is 1.
4. The line is 2 + 1 = 3.

All conversions use the same walk, with a different count to compare and to add:

| Ropey method | Compare | Add |
|---|---|---|
| `char_to_line(i)` | chars | line breaks |
| `line_to_char(l)` | line breaks | chars |
| `char_to_byte(i)` | chars | bytes |
| `char_to_utf16_cu(i)` | chars | chars + surrogates |

Each level costs one scan of at most 24 slots. The leaf scan is a SIMD scan of at most about 990
bytes. Thus a lookup is O(log n) with a small constant.

## 4. How an insert works

![The tree before and after insert(14, "1234"): the leaf splits, node B gets a slot, the counts change on the path](diagrams/rope-insert.svg)

An insert has three steps:

1. Walk down to the leaf that holds the char index, as in a lookup.
2. Insert the text into the leaf chunk. If the chunk is then too large, split it into two or more
   leaves. The parent gets one slot for each new leaf. If the parent is then full, it splits too,
   and the split can go up to the root. If the root splits, the tree gets one level deeper.
3. On the way back up, update the slot totals on the path.

A delete is the same, but leaves and nodes that become too small merge with a neighbor.

Only the nodes on one path change. If another rope shares the tree (a clone), ropey copies those
nodes first (`Arc::make_mut`), and the other rope keeps the old version.

## 5. Char indices and the other units

vibi uses **char indices** for all positions in `core` and `editor`. A char index is the number of
`char`s (Unicode scalar values) before the position. The reasons:

- Ropey 1.x indexes by char. Its char methods need no conversion.
- A char index never points into the middle of a UTF-8 sequence. A byte index can, and then a
  slice panics.
- An LSP position in the `utf-32` encoding is a char index within the line (Phase 2).

Other units appear only at the edges of the program:

| Unit | Where | Conversion |
|---|---|---|
| line and col (chars) | `j`, `k`, the renderer, ex line numbers | `core::position` |
| display column (cells) | `want_col`, the renderer, block selections | `core::width` |
| bytes | file I/O, tree-sitter (Phase 3) | `Rope::char_to_byte` |
| UTF-16 code units | LSP servers without `utf-32` support (Phase 2) | `Rope::char_to_utf16_cu` |

A char is not a grapheme. For example, `é` can be two chars (`e` and U+0301). Phase 3 adds grapheme
boundaries for cursor movement. Positions stay char indices.

## 6. Changesets

![The changeset Retain 2, Delete 1, Insert "XY", Retain 3 applied to "abcdef" gives "abXYdef"](diagrams/changeset.svg)

A `ChangeSet` describes one edit to the whole document. It is a list of ops that walks the
document from the start to the end:

| Op | Meaning |
|---|---|
| `Retain(n)` | Keep the next `n` chars. |
| `Delete(n)` | Remove the next `n` chars. |
| `Insert(s)` | Add `s` at the current point. |

The `Retain` and `Delete` lengths add up to the length of the old text (`len_before`). The `Retain`
lengths and the `Insert` lengths add up to the length of the new text (`len_after`).

### Why changesets

A changeset is a value. vibi computes it first and applies it after. One value gives three things:

1. **The edit.** `apply(&mut rope)` walks the ops with one index and calls `Rope::remove` and
   `Rope::insert`.
2. **The undo record.** `invert(&old_rope)` gives the changeset that goes back. A `Delete` becomes
   an `Insert` of the deleted text, and an `Insert` becomes a `Delete`. For this reason, `invert`
   needs the text from *before* the edit.
3. **The position map.** `map_pos(pos, assoc)` gives the new place of an old position. Cursors,
   marks, diagnostics and the other views of the same document use it.

### Several cursors, one changeset

![Two edits ("foo" → "quux" twice) in one changeset, and three cursors mapped through it](diagrams/changeset-map.svg)

`ChangeSet::from_edits(len, edits)` builds one changeset from a sorted list of
`Edit { start, end, text }`, one for each cursor. The result is one undo step and one LSP change
notification. The cursors that did not make an edit still move to the correct place.

`map_pos` has three rules:

- **In a retained range**, the position moves by the size change before it.
- **In a deleted range**, the position moves to the end of that range. Then it maps as a position
  at the gap.
- **At an insert**, `Assoc` selects the side. `Assoc::Before` stays before the new text, and
  `Assoc::After` goes after it. A cursor that types uses `After`.

Two more values of `Assoc` are for a position that stays on its line and at its text. In a replaced
text (`VjU`, `r`), such a position keeps its distance from the start of that text, and a position
after that text stays after it. They differ only at an insert:

- `Assoc::LineStart` is for the start of a line. If the new text has a line break (`O`, `P`), the
  position goes to the char after the last one, else it stays before the new text.
- `Assoc::InLine` is for a position after the start of a line. It stays before the new text.

### Marks: `Change`

A `ChangeSet` does not know if a position is at the start of a line, and it does not know that `:m`
moves lines: the ops are a delete and an insert. `core::change::Change` keeps the changeset with
these two facts, and `Change::map_mark` is the one rule for each position that must stay on its line
and at its text:

| Position | Where it is mapped |
|---|---|
| the marks (`editor::marks`), the lines of `:g` (`Document::tracked`) | `Document::apply`, undo, redo |
| the entries of the jump list, the cursors of the other windows | `Editor::sync_views`, after each event |

```text
ab␊cd␊      a mark on the `c`: 3
ab␊X␊cd␊    `O` inserts "X␊" at 3, the start of a line: the mark goes to 5
AB␊CD␊      `VjU` replaces 0..6: the distance is 3, so the mark stays at 3
cd␊ab␊      `:2m0` moves 3..6 to 0: the mark goes to 0
```

An edit must thus change only the lines that it is about. `:%!sort` replaces each line with the
line of the same number, and not the whole text at once: each mark stays on its line number. A new
line below an empty line goes to the start of the next line (`edit::lines_below`), because the start
and the end of an empty line are the same place.

A map through a delete and then through its undo loses the place. `editor::noted` keeps the marks and
the last selection of each revision, and undo and redo restore them.

### Canonical form

`ChangeSet::push` keeps the ops in one canonical form:

- There are no zero-length ops.
- Two adjacent ops never have the same kind. `push` merges them.
- In a gap, `Delete` comes before `Insert`. `push` moves a `Delete` in front of an `Insert` that
  is already there.

With this form, equal edits give equal changesets, and tests can compare changesets directly.
`invert` produces `Insert` then `Delete` for a replace, and `push` reorders them.

### Where the code is

| What | Where |
|---|---|
| ops, `Edit`, `Assoc` | `src/core/changeset.rs` |
| build: `identity`, `from_edits`, `insert`, `delete`, `replace`; `Edit` has the last three, too | `src/core/changeset.rs` |
| use: `apply`, `invert`, `map_pos`, `is_empty` | `src/core/changeset.rs` |
| canonical form: `push`, `merge_or_push` | `src/core/changeset.rs` |
| marks: `Change`, `map_mark`, `move_lines` | `src/core/change.rs` |
| history: steps, the undo tree, undo, redo and `jump` | `src/core/history.rs` |
| the full path from a key to a changeset | [walkthroughs/edit-key.md](walkthroughs/edit-key.md) (Task 1.9) |

## 7. Undo history

`core::history::History` stores the changesets of one document in **steps**. One step is what one
`u` undoes. A step holds a list of `(forward, inverse)` changeset pairs, the cursors before the
step and the cursors after it.

```mermaid
sequenceDiagram
  participant C as command
  participant H as History
  C->>H: begin_step(cursors)
  C->>H: record(forward, inverse)
  C->>H: record(forward, inverse)
  C->>H: end_step(cursors)
  Note over H: push the step on the undo stack,<br/>clear the redo stack
  C->>H: undo(&mut rope)
  Note over H: apply the inverses in reverse order,<br/>return the cursors from before the step
```

Rules:

- An insert session (from `i` to `Esc`) is one step. It records one changeset for each typed key.
  Thus `u` reverts the whole insert, as in vi.
- Steps nest. `begin_step` inside an open step adds a level; only the outermost `end_step` closes
  the step. A command that calls other commands (`:g` with `J`) makes one step. The calls are
  always in pairs, in the same function.
- Insert and replace mode use a **session**, not a level. `begin_session` starts insert mode (`i`,
  `o`, `c`, `R`), and `Editor::exit_insert` calls `end_session` on `<Esc>`. A session is a flag:
  `o` starts the session before it adds the line break, then `begin_insert` starts it again, and
  that does nothing. The step closes when the session ends and no `begin_step` level is open. With
  levels, `o` opened two levels and `<Esc>` closed one: the step stayed open, and all later
  changes joined it. One `u` then undid all of them.
- An undo, a redo or a jump closes the open step, but keeps the session. After `<C-o>u` in insert
  mode, the typing until `<Esc>` is again one step.
- A step without changes is dropped. A failed command does not add an empty undo entry.
- An edit that puts the same text again is not a change: `rb` on a `b`, `~` on a digit, `:s/a/a/`.
  `Document::apply_edits` drops each such edit (`Edit::changes`), and `apply_change` ignores a
  changeset that has no insert and no delete. Thus there is no step, the next `u` undoes a change
  that you can see, `<C-r>` still works, and `[+]` does not appear. If one cursor or one line
  changes, there is one step. Vim makes a step in each case. The rule is for one edit, not for an
  insert session: `cwab<Esc>` on `ab` deletes and inserts, so it makes a step.
- `record` outside a step is a bug and panics. `Document::apply` (Task 1.7) opens a step when no
  step is open.
- A closed step becomes a **revision**: a node of the **undo tree**. See §7.1.

### 7.1 The undo tree

Revision 0 is the root: the text at load. Each closed step adds a child to the current revision,
and the child becomes the current revision. The number of a revision is its index in the list of
revisions. Thus the numbers count up in the order of the changes (the sequence number of Vim), and
a parent always has a smaller number than its child.

```text
  0 ── 1 ── 2 ── 3        after 3 changes, `u` `u` goes to 1
            │
            └─── 4        a new change at 1 adds child 4: 2 and 3 stay
```

| Key | Move | How |
|---|---|---|
| `u` | to the parent | apply the inverses of the step, in reverse order |
| `<C-r>` | to `last_child` | apply the forward changesets of the child |
| `g-`, `g+` | to the number one lower or one higher | `jump` |
| `:undo` picker | to any revision | `jump` (see §7.2) |

- `last_child` is the child that redo goes to. A new change sets it to the new child. An undo sets
  it to the child that the undo came from. Thus `u` then `<C-r>` always comes back.
- `jump(target)` walks up from the current revision to the common ancestor (inverses), then down
  to the target (forward changesets). A parent has a smaller number than its child, so the walk
  moves the larger of the two numbers up until they meet. No set and no depth field are necessary.
  Each parent on the path points its `last_child` at the path.
- **Memory.** The tree stores changesets only, never a full text. A changeset holds the inserted
  text and the lengths of the kept and deleted parts. The inverse holds the deleted text.
  `text_at(id)` builds the text of any revision: clone the current rope (the clone shares all
  nodes, see §4), then apply the changesets on the path. The `:undo` picker uses it for its
  preview. It needs no cache: a text is built only for the revision that the picker shows.
- `changed_lines(id)` gives the lines of a revision that its step changed. Each changeset gives
  its changed ranges (`ChangeSet::changed_ranges`), and the later changesets of the step map them.
- **Time.** The core has no clock. After each event, the app calls `History::stamp` with its
  clock, and each new revision gets that time. Tests use a fake clock, so the times in the picker
  are exact.
- `revision()` is the number of the current revision. A document stores the revision at its last
  save. If the two are different, the document is modified. A new change always gets a new number.
  An undo back to the saved revision makes the document not modified again:

| Action | Tree | `revision()` | Saved at 1: modified? |
|---|---|---|---|
| edit A | 0 ── 1 | 1 | no |
| `u` | 0 ── 1 | 0 | yes |
| edit B | 0 ── 1, 0 ── 2 | 2 | yes, B is not A |
| `g-` | 0 ── 1, 0 ── 2 | 1 | no, back at A |

### 7.2 The `:undo` picker

`:undo` (`:undotree`) sets `PickerRequest::UndoTree`. `App::open_undo_tree` opens a
`ui::undo_tree::UndoTree` layer for the focused document.

```text
╭─ undo tree ────────────────────────────────────────╮
│ @ 3  1m ago          │ 1 one                       │
│ | * 2  3m ago  saved │ 2▎three                     │
│ |/                   │                             │
│ * 1  4m ago          │                             │
│ * 0  original        │                             │
╰────────────────────────────────────────────────────╯
```

- **Left pane.** `ui::undo_graph::layout` gives one row for each revision and one row for each
  join of two lanes. The order is a depth-first walk from the root, older child first, reversed.
  Each node then comes after all of its descendants, and each subtree is a block of adjacent rows.
  A leaf gets a new lane at the right. The lanes that wait for a node are always the rightmost
  lanes, so a join (`/`) never crosses a lane.
- **Right pane.** `History::text_at` of the selected revision, with a `▎` on each line of
  `History::changed_lines`. The picker keeps the text of the selected revision only.
- **Ages.** The app gives its clock time when it opens the picker. The revisions have the app
  clock time from `History::stamp`, so the ages in a test are exact.
- `<Esc>` closes the layer and changes nothing. `<CR>` calls the `accept` function that the app
  gives (`app::pickers::jump_to_revision`): `Document::jump_to_revision`, then the cursors of the
  last step. The UI layer does not change the editor itself.
