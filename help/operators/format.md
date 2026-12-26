---
tags: gqq
---
# gq: format or reflow lines

`gq{motion}`, `[count]gqq`

Format the lines that {motion} touches. If `cfg.formatters` has an
external formatter for the file's language (|config|), vibi pipes the
lines to it and replaces them as one undo step.

Otherwise, vibi asks the language server for range formatting. If the
buffer has no server, or the server cannot format a range, vibi reflows
the lines to |'textwidth'| (or 80 cells when |'textwidth'| is 0). Use
|:format| for the whole buffer, or |:reflow| to reflow directly.

See also: |:format| |:reflow| |'textwidth'| |lsp|
