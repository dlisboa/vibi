# p, P in visual mode: paste over the selection

`["x][count]p`, `["x][count]P`

Replace the selection with the text of register `x`, [count] times. The old
text goes to the unnamed register, so `p` again pastes it back.

Whole lines stay whole: over a linewise selection, a word becomes a line,
and lines over a part of a line split it. In blockwise mode, each line of
the block gets the text; whole lines go below the block.

See also: |p|
