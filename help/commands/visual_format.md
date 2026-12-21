# gq in visual mode: format or reflow

`gq`

Format the selected lines with the language server (|lsp|). If the buffer
has no server, or the server cannot format a range, reflow the lines to
|'textwidth'| (or 80 cells when |'textwidth'| is 0).

See also: |gq| |:reflow|
