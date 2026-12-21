# o: open a line below

`[count]o`

Open a new line below the cursor line and start insert mode. The new line
adds one indent level after a block opener, or continues the comment prefix
when the cursor is on a comment line for the buffer's language.

In visual mode, `o` goes to the other end of the selection (|v_o|).

See also: |O| |insert|
