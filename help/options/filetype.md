---
tags: 'filetype' 'ft'
---
# 'filetype': the language of the buffer

`'filetype'` `'ft'`, text, buffer-local, not in `:set` listing

The language of the buffer: `yaml`, `rust`, `json`. vibi detects it when
the file opens: a rule in `user_config.rs` first, then the extension,
the file name or the `#!` line.

    :set ft?          show it: filetype=yaml
    :set ft=json      set it, as `:filetype json` does
    :set ft=sh        a short name: filetype=shellscript

`<Tab>` after `ft=` completes the ids.

Each buffer has its own value. `:set` with no argument does not show
it, because it lists only the on/off options.

See also: |:filetype| |options|
