# Surround

Code: `src/core/surround.rs` (delimiters), `src/commands/surround.rs` (commands),
`src/input/pending.rs` (`Pending::surround`), `src/app/which_key.rs` (the popup after `s`).

| Keys | Action |
|---|---|
| `s{motion}{c}`, `s{object}{c}` | Add the delimiters of `c` around the range: `saw)`. |
| `ss{c}`, `S{c}` | Add them around the line, without the indent. A count takes more lines. |
| `ds{c}` | Delete the innermost delimiters of `c` around the cursor. |
| `cs{old}{new}` | Change the delimiters of `old` to the delimiters of `new`. |
| `s{c}`, `S{c}` (visual) | Add the delimiters around the selection, then go back to normal mode. |

vibi has no `ys`: `y` then `s` forms no command and cancels. In visual mode, `s` is not the vi
change key; use `c`.

## The chars

| Char | Adds | Finds |
|---|---|---|
| `)` `b` | `(foo)` | the innermost `( )` |
| `(` | `( foo )` | the innermost `( )` and the blanks inside it |
| `]` `r`, `[` | as `)`, `(` | `[ ]` |
| `}` `B`, `{` | as `)`, `(` | `{ }` |
| `>` `a`, `<` | as `)`, `(` | `< >` |
| `t` | a tag from the prompt: `div class="x"` gives `<div class="x">` and `</div>` | the innermost tag pair |
| `"` `'` `` ` `` | the quote on each side | the quotes around the cursor, on its line |
| other | the char on each side | nothing: `ds` fails |

A charwise range drops its trailing white space first, so `sw*` on `foo bar` gives `*foo* bar`.

## How the keys resolve

`s` is the operator `Operator::Surround` in normal mode (it replaces the vi substitute key), and
`S` is `Action::Surround` with no operator, which runs the line form. `d` and `c` are also
operators. In the operator-pending map, `s` is `Action::Surround`, and
`Pending::surround` decides by the pending operator:

```
s              operator := Surround, wait for a motion
s  iw          Resolution::OperatorObject(Surround, word)  → held: wait for one char
s  iw  )       Run, char_arg = ')'
s  s  "        Run OperatorLine(Surround), char_arg = '"'
d  s  )        Run Command(delete_surround), char_arg = ')'
c  s  "  )     Run Command(change_surround), char_arg = '"', char_arg2 = ')'
y  s           Cancel
```

In visual mode, `s` and `S` are `AwaitChar(Command(visual_surround))`. The command reads the
selection ranges, ends visual mode, and calls `run_operator` with the surround operator. It does not
start insert mode.

- `run_operator` drops ranges that overlap. With two cursors on one line, `V` selects the same line
  twice, and `VS(` adds one pair.
- A block gives one range per line, so `<C-v>jlS)` on two lines `abc` gives `(ab)c` on each. The
  pairs are one changeset. One cursor stays one: it goes to the first pair.
- A line that has no text in the block gets no pair. If no line has text (the block is right of the
  text, or on an empty line), `s` and `S` change nothing, as `d` does.

## The which-key popup after `s`

With the surround operator pending and no motion keys yet, `Pending::waiting` returns
`Waiting::Objects` instead of `Waiting::Group("motion", …)`. The popup (`object_entries` in
`src/app/which_key.rs`) shows only the groups `a` (around) and `i` (inner), with the title
`surround`. After `a` or `i`, the popup shows the text objects of that group, as after `d`.
The lookup still uses the full operator-pending map, so `sw"` and `s$'` work; the popup does not
show these motions. `ds` and `cs` are not affected: after `d` or `c`, the popup shows all motions.

`commands::execute` copies `char_arg` to `Editor::op_char`, where the surround operator reads it.
Because the char is in the `Resolved` command, `.` repeats the surround with the same char.

## Edits

All the commands replace delimiters (`surround::replace`). `ds` and `cs` look up the delimiters at
each cursor, sort them and drop duplicates. If one cursor has no delimiters, nothing changes. `s`
and `S` replace empty delimiters at the two ends of each range.

With cursors in nested pairs, the two edits of the inner pair are between the two edits of the outer
pair: `ds(` on `(|a (|b) c)` gives `a b c`. `replace` sorts the edits by position, because a
changeset needs them in that order.

The edits of all cursors are one changeset, so each command is one undo step. The cursors go to the
start of each open delimiter.

## The tag prompt

With `t`, the command stores its delimiters in `Editor::surround_request` and opens the command
line with the prefix `<`. `<CR>` calls `surround::submit_tag`; `<Esc>` drops the request. The prompt
has no history. `.` does not repeat a tag surround (see [known-issues.md](known-issues.md)).
