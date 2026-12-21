# 'linebreak': wrap at word boundaries

`'linebreak'`, `'lbr'`, on/off, default on

When |'wrap'| is on, break long lines at whitespace boundaries instead of
splitting words in the middle. If a single word is wider than the row,
vibi splits that word at the row edge.

Does not change the buffer text.

Change it with `:set lbr` / `:set nolbr` (|:set|) or in `user_config.rs`
(|config|).

See also: |'wrap'| |'breakindent'| |options|
