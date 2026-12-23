---
tags: ==
---
# =: reindent

`={motion}`, `[count]==`

Format the lines that {motion} touches with the language server (|lsp|),
as |gq| does. If the buffer has no server, or the server cannot format a
range, vibi indents each line from the syntax tree. It knows Rust,
JavaScript, TypeScript, Go, C, Lua, Ruby, shell, Fish and HTML.

For other languages, and for a line in a syntax error, vibi matches
brackets, language block rules and `/* ... */` block comments.

Lines in a multi-line string do not change. In Python, YAML and Markdown
the indent is a part of the text, so vibi leaves these files unchanged.

|o|, |O| and <CR> in insert mode use the same rules for a new line.

See also: |>| |gq|
