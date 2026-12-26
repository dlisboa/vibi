# :format: format the buffer

`:form`, `:fmt`, `:[range]format`

Format the buffer (or the given range) as one undo step.

If `cfg.formatters` configures an external CLI formatter for the file's
language (|config|), vibi pipes the text to its stdin and replaces it with
stdout. On a non-zero exit or missing binary, the buffer stays intact and
stderr appears as an error.

Otherwise, vibi asks the language server to format, with |'tabstop'| and
|'expandtab'|. If you change the text before the reply arrives, vibi drops
the reply.

See also: |gq| |'autoformat'| |lsp|
