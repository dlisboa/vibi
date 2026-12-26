# gv: select the last selection again

`gv`

Start visual mode with the last selection of this buffer, of the same
kind. The selection follows its lines when you add or delete lines above
it, and its columns stay the same. If a line is now shorter, the selection
stops at the end of the line. A block that you made with `$` still goes to
the end of each line.

See also: |visual|
