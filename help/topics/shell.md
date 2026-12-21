# Shell commands

|:!|        `:!cmd` runs a command; `:%!sort` filters lines through it
|:read|     `:r !cmd` inserts the output of a command
|!|         `!ip` opens `:.,.+N!` for the lines of a motion
|:sh|       `:sh cmd` shows the output of a command in a popup
|:suspend|  `:suspend`, `:stop` or `<C-z>` returns to the parent shell

Commands run with `$SHELL -c` (`/bin/zsh` if it is not set). In a command,
`%` and `{filepath}` are the path of the current file; `{filedir}` and
`{filename}` are its parts (see |:sh|). A filter that fails does not change
the buffer.
