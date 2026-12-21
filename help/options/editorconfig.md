# 'editorconfig': apply .editorconfig files

`'editorconfig'` `'ec'`, on/off, default on

When on, vibi reads `.editorconfig` files from the file's directory up to
`/`, stopping at `root = true`. Matching properties apply to that buffer
only and do not change global options or other buffers.

Supported properties: `indent_style`, `indent_size`, `tab_width`,
`end_of_line`, `insert_final_newline`, `trim_trailing_whitespace`,
`charset`, and `max_line_length`.

Precedence, from lowest to highest:
- defaults, `user_config.rs` (|config|), and per-language defaults
- auto-detected file indentation
- `.editorconfig` for the buffer's path
- runtime `:set` (|:set|), which overrides the current buffer

Change it with `:set noec` (|:set|) or in `user_config.rs` (|config|).

See also: |options| |'tabstop'| |'expandtab'|
