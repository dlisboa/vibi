# 'autoformat': format the buffer before saving

`'autoformat'` `'af'`, on/off, default off

When on, |:write|, |:wq|, |:xit| and `<C-s>` format the buffer before
writing it to disk.

If `cfg.formatters` has an external formatter for the file's language,
vibi runs it synchronously before writing (including for |:wall| and
|:wqall|). A formatter spec can set its own `auto_format` override.

Without an external formatter, vibi asks the buffer's language server to
format, applies the edits on reply if the buffer did not change, and then
writes. If the formatter fails or the server does not reply within 2 s,
vibi writes the buffer without formatting and shows the error.

Add `!` (`:w!`, `:wq!`, `:x!`) to write without auto-formatting.

Change it with `:set af` (|:set|) or in `user_config.rs` (|config|).

See also: |:format| |options| |lsp|
