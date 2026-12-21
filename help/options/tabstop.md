# 'tabstop': the width of a tab

`'tabstop'` `'ts'`, number, default 4

The width of a tab stop, in columns. A tab char shows up to the next stop,
`<Tab>` in insert mode and `>` use it.

Change it for the current buffer with `:set ts` (|:set|). Set global or
per-language defaults in `user_config.rs` with `cfg.language_indent`
(|config|).

See also: |options| |'expandtab'|
