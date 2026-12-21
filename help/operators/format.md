---
tags: gqq
---
# gq: format lines

`gq{motion}`, `gqq`

Format the lines that {motion} touches. If `cfg.formatters` has an
external formatter for the file's language (|config|), vibi pipes the
lines to it and replaces them as one undo step.

Otherwise, vibi asks the language server for range formatting. The server
must support range formatting; else a message says so. Use |:format| for
the whole buffer.

See also: |:format| |lsp|
