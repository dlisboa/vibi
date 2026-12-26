---
tags: modifiable
---
# Buffers

A buffer is a file in memory. vibi keeps each opened file loaded until you
delete its buffer, so a window can show it again at once.

|:ls|          list the buffers
|:buffer|      show a buffer by number or name
|:bnext| |:bprevious|   the next or previous buffer
|:bdelete|     unload a buffer
|<C-^>| |:balt|   the alternate buffer (the one shown before)
|:edit|        open a file
|:args|        open several files; show the argument list
|:wall|        write all changed buffers
|:recover|     load the unsaved text from a crash
|:filepath|    show the absolute path of the file

A change of buffer is a jump: |<C-o>| goes back to the old buffer and
position, and |<C-i>| comes back (|marks|).

## Buffers that are not modifiable

These buffers are not modifiable: a help page, a file that you cannot
write (the status line shows `[RO]`), and the server log of |:lsp-log|.
In them, a command that changes the text fails with "Buffer is not
modifiable", and no command starts insert or replace mode. Movement,
yank, search, windows and the ex commands that do not change the text
work as usual.
