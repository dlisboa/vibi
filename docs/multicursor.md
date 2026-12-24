# Multiple cursors

Code: `src/core/cursor.rs`, `src/commands/multicursor.rs`, `src/commands/operators.rs`,
`src/commands/edit.rs` (`edit_each`, `paste_each`, `join`), `src/commands/insert.rs`.

A view holds a `Cursors` value: a list of `Cursor`s and the index of the **primary** cursor. The
primary cursor decides scrolling, the status line position and the terminal cursor. The other
cursors are drawn with the theme style `secondary_cursor`.

## Keys

| Key | Mode | Action |
|---|---|---|
| `<C-n>` | normal | Select the word under the cursor. Store `\<word\>` in `Editor::multi_pattern`. |
| `<C-n>` | visual | Add a selection at the next match after the last selection (wraps). A line break at the end of the first selection (`v$`) is left out: a match cannot contain it. |
| `<C-x>` | visual | Remove the newest selection, then add the match after it (skip). |
| `<C-p>` | visual | Remove the newest selection. |
| `<A-n>`, `gC` | normal | Select every match of the word under the cursor. |
| `<A-j>`, `<A-k>` | normal | Add a cursor on the line below or above, in the same display column. |
| `<A-,>` | normal | Remove the primary cursor. The previous cursor becomes primary. |
| `<Esc>` | normal | Keep only the primary cursor. |

The newest cursor is always the primary cursor (`Cursors::push_primary`), so `<C-x>` and `<C-p>`
act on the newest selection.

## The rules

1. **Merge.** `Cursors::normalize` sorts the cursors and merges two cursors at the same position or
   two selections that overlap. The merged cursor is primary if one of the two was primary.
2. **One changeset.** An edit at N cursors is one `ChangeSet::from_edits`, thus one undo step and
   one LSP change. The cursors that did not edit move with `map_pos`. A cursor that did edit goes to
   the start of its own edit, or to an offset from it. `Document::apply_edits` returns these starts.
3. **Motions** move each cursor on its own, then `normalize` runs.
4. **Insert mode** types at each cursor (`insert.rs`, `edit_each`). `i a I A` move each cursor
   before the session starts.

## Operators

`operators::operate` computes one `OpRange` per cursor (`OpRanges::of_cursors`), then calls
`operators::run_operator`:

```
cursors        ranges                      one changeset           cursors after
 |foo |bar  →  [0,4) [4,8)  → drop overlaps → Delete 4, Delete 4 → map start of each range
```

- One cursor is a list of one range. The code is the same for one and for several ranges. The module
  doc of `operators.rs` lists the few differences.
- An edit that changes nothing at any cursor makes no undo step (see [rope.md](rope.md) §7). If it
  changes text at one cursor or more, that is one undo step for all cursors.
- `OpRanges::without_overlaps` sorts the ranges and drops a range that overlaps the range before it.
- `d` joins whole lines that touch into one edit (`delete_edits`). A delete of the last line also
  deletes the line break before it, and that line break can be in the range of the cursor above.
- Two edits can touch: `v<C-n>rx` on `aab` replaces `0..1` and `1..2`. The changeset merges them to
  `Delete 2, Insert "xx"`, and `map_pos` then gives one place for both starts, so the two cursors
  would become one. `changeset::new_starts` adds the length changes of the edits before each edit
  instead: `0` and `1`. If the text between two cursors is deleted (`x` on `|a|ab`), their starts are
  equal, and the cursors do become one.
- `!` (filter) and `gq` act on the primary range only. A shell command per cursor is not useful.
- Visual `d c y r p ~ u U` use the selection of each cursor (`visual::selection_ranges`). Block
  selections keep their own path (`block_operator`). Visual `s` uses `selection_ranges` for a block
  too: there, a cursor has one range per line.
- `r` and `~` follow the same rule with a count: `edit_each` drops an edit that overlaps the edit
  before it.
- Visual `>` `<` `=` and `J` take the whole lines of each selection. Selections that share a line
  become one range (`OpRanges::merged_lines`). `gq` takes the primary range only.
- `J` joins at each cursor, top down, in one step. Cursors on lines that an earlier join already
  took are dropped.

## Registers

`Yank::parts` holds one string per cursor. `Yank::text` holds the parts joined with `\n`. In a
linewise yank each part already ends with `\n`, also for a last line without a line break, so
`Yank::text` is the parts with nothing between them.

| Cursors at paste | `parts.len()` | Result |
|---|---|---|
| N | N | Each cursor pastes its own part, in document order. |
| N | other | Each cursor pastes `text`. |

Visual `p` follows the same table (`Yank::part`), with one selection per cursor.

Whole lines go below or above the line of each cursor. If the last line has no line break,
`paste_lines_edit` puts one before the pasted lines and takes the one after them away. Each cursor
then goes to the first non-blank char of its first pasted line. One cursor uses the same functions.

## Dot repeat

`.` replays the keys of the last change. The cursors at the time of `.` are the cursors that the
keys act on, so `dw.` with two cursors deletes two words at each cursor.
