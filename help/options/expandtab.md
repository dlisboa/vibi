# 'expandtab': insert spaces for tabs

`'expandtab'` `'et'`, on/off, default off

`<Tab>` in insert mode, auto-indent and the indent operators insert spaces,
not tab chars. By default, Ruby and JSON use `expandtab` with width 2, and
all other languages use tabs with width 4. Opening a file auto-detects its
style for that buffer without changing the defaults.

Change it with `:set et` (|:set|) or in `user_config.rs` (|config|).
A matching `.editorconfig` (`indent_style`) overrides it for that buffer
(|'editorconfig'|).

See also: |options| |tabstop| |'editorconfig'|
