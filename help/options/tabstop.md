# 'tabstop': the width of a tab

`'tabstop'` `'ts'`, number, default 4

The width of a tab stop, in columns. A tab char shows up to the next stop,
`<Tab>` in insert mode, auto-indent and `>` use it. When vibi opens a file,
it detects space indentation for that buffer without changing the default.

Change it with `:set ts` (|:set|) or in `user_config.rs` (|config|).

See also: |options|
