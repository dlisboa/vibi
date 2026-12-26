# s, S in visual mode: surround the selection

`s{char}`, `S{char}`

Add the delimiters of {char} around the selection, then go back to
normal mode: `ves)` gives `(word)`. Visual `s` does not change the text
and does not start insert mode. A linewise selection gets the delimiters
around its text, without the indent. `s(` adds spaces inside:
`( word )`. `st` asks for a tag. With several selections, each one gets
the delimiters. In blockwise mode, each line of the block gets them.

See also: |surround|
