---
tags: i_<C-r> i_<C-o> i_<C-x> i_<Esc>
---
# Insert mode

Start it with |i| |a| |I| |A| |o| |O| |gi|, or with |c| and |s|. `<Esc>`
leaves it. One insert session is one undo step, and |.| repeats it. A
buffer that is not modifiable has no insert mode (|buffers|).

|i_<CR>|        a new line with the same indent
|i_<BS>|        delete the char before the cursor
|i_<Del>|       delete the char under the cursor
|i_<Tab>|       a tab or spaces (|'expandtab'|)
|i_<C-w>|       delete the word before the cursor
|i_<C-u>|       delete to the start of the line
|i_<Left>| |i_<Right>| |i_<Up>| |i_<Down>| |i_<Home>| |i_<End>|   move
|i_<C-k>|       the signature of the call (|lsp|)
|i_<C-x><C-o>|  complete with the language server

Typing `(` `[` `{` `"` `'` or a backtick also inserts the closing char, and
typing the closing char moves over it (|'autopairs'|).

When |'textwidth'| is non-zero and |'autowrap'| is on, typing past that
width breaks the line at a word boundary and continues comment, quote, or
list prefixes.

`<C-r>{reg}` inserts the text of a register. `<C-o>` runs one normal-mode
command, then insert mode goes on. Its changes are part of the same undo
step. If the command starts insert mode itself (`<C-o>o`), that insert
continues, and `<Esc>` ends it.

With a count, the typed text repeats at `<Esc>`: `3ihi<Esc>`.
