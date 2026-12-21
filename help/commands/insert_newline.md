# <CR> in insert mode: new line

`<CR>`

Insert a line break and indent the new line. After a block opener (`{`,
`(`, `[`, `:` in Python or YAML, or keyword blocks), the new line adds one
indent level. Between matching empty brackets (`{}`, `()`, `[]`), the
closing bracket moves to its own line at the outer indent.

Inside a comment line (`//`, `///`, `//!`, `#`, `--` or `/* ... */` for the
buffer's language), `<CR>` continues the comment prefix. A second `<CR>` on
an empty continued comment strips the prefix and keeps the base indent.
With several cursors, each cursor breaks its line.

See also: |insert| |o| |O|
