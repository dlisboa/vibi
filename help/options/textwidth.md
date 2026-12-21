# 'textwidth': maximum line width for hard-wrap

`'textwidth'` `'tw'`, number, default 0 (off)

Set the maximum display width, in screen cells, for |:reflow|, the |gq|
reflow fallback, and insert-mode auto-wrap (|'autowrap'|). Set to 0 to turn
off insert-mode auto-wrap; explicit |:reflow| and |gq| then default to 80.

Change it with `:set tw=80` (|:set|) or in `user_config.rs` (|config|).

See also: |options| |'autowrap'| |:reflow| |gq|
