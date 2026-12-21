# 'tabstop': the width of a tab

`'tabstop'` `'ts'`, number, default 4

The width of a tab stop, in columns. A tab char shows up to the next stop,
`<Tab>` in insert mode, auto-indent and `>` use it. By default, Ruby and
JSON use 2 spaces, and all other languages use tabs of width 4. Opening a
file detects space indentation for that buffer without changing defaults.

Change it with `:set ts` (|:set|) or in `user_config.rs` (|config|).
A matching `.editorconfig` (`tab_width` or `indent_size`) overrides it
for that buffer (|'editorconfig'|).

See also: |options| |expandtab| |'editorconfig'|
