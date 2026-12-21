---
tags: gqq
---
# gq: format or reflow lines

`gq{motion}`, `[count]gqq`

Ask the language server to format the lines that {motion} touches. If the
buffer has no server, or the server cannot format a range, reflow the lines
to |'textwidth'| (or 80 cells when |'textwidth'| is 0). Use |:format| for
the whole buffer, or |:reflow| to reflow directly.

See also: |:reflow| |'textwidth'| |lsp|
