# Marks and the jump list

|m|        set a mark: `ma` (in this buffer), `mA` (an uppercase mark)
|'| |`|    go to the line or the exact position of a mark

| Mark | Position |
|---|---|
| `a` - `z` | set with `m` |
| `'` | before the last jump |
| `.` | the last change |
| `<` `>` | the start and end of the last visual selection |

A mark stays on its line when lines are added or deleted above it, and
when |:move| moves the line. It also stays when its text is replaced
(`VU`, `r`). After an undo, a mark is where it was before the change.

## The jump list

The page |jumplist| has the full rules.

A jump is a motion that can go far: |G| |gg| |%| |/| |n| |'| |H| |gd| and
`:42`. A change of buffer or help page is a jump too: |:edit| |:buffer|
|:bnext| |<C-^>|, a picker (|<Space>f| |<Space>b| |<Space>o| |<Space>s|),
|:help| and |<C-]>|. Each jump saves the old position and its buffer.

|<C-o>|    go back in the jump list
|<C-i>|    go forward (`<Tab>` is the same key)
|<Space>j| pick a position of this buffer from the jump list

An entry in another buffer shows that buffer: in the window that shows
it already, else in this window. An entry in a help page shows the page
again in the help window. `<C-o>` and `<C-i>` skip an entry whose buffer
is deleted.

As in vim, a jump after `<C-o>` keeps the newer entries: the new entry
goes at the end of the list. Two jumps in a row from the same line make
one entry. An entry follows its text when lines change above it. The
list keeps 100 entries.
