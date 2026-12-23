---
tags: ==
---
# =: reindent

`={motion}`, `[count]==`

Format the lines that {motion} touches with the language server (|lsp|),
as |gq| does. If the buffer has no server, or the server cannot format a
range, vibi reindents each line by matching brackets, language block rules
and `/* ... */` block comments. Each line uses the rules of its own
language, so a `<script>` in HTML indents as JavaScript.

See also: |>| |gq|
