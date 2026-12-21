# 'expandtab': insert spaces for tabs

`'expandtab'` `'et'`, on/off, default on

`<Tab>` in insert mode and the indent commands insert spaces, not tab
chars.

Change it for the current buffer with `:set et` (|:set|). Set global or
per-language defaults in `user_config.rs` with `cfg.language_indent`
(|config|).

See also: |options| |'tabstop'|
