# 'wrap': soft wrap long lines

`'wrap'`, on/off, default off

Wrap lines wider than the window across multiple screen rows instead of
scrolling sideways. Does not insert newlines into the file.

By default, soft wrap breaks at word boundaries (|'linebreak'|), aligns
continuation rows with the line's leading indent (|'breakindent'|), and
draws a muted `↪ ` indicator before continuation text. Set
`wrap_indicator` in `user_config.rs` (|config|) to change or hide the
marker.

Use |gj| and |gk| to move by screen row.

Change it with `:set wrap` (|:set|) or in `user_config.rs` (|config|).

See also: |'linebreak'| |'breakindent'| |options| |gj| |gk|
