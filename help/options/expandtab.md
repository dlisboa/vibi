# 'expandtab': insert spaces for tabs

`'expandtab'` `'et'`, on/off, default on

`<Tab>` in insert mode, auto-indent and the indent operators insert spaces,
not tab chars. When vibi opens a file, it detects tabs or spaces for that
buffer without changing the global default.

Change it with `:set et` (|:set|) or in `user_config.rs` (|config|).

See also: |options|
