# 'breakindent': indent wrapped continuation rows

`'breakindent'`, `'bri'`, on/off, default on

When |'wrap'| is on, indent wrapped continuation rows to match the leading
whitespace of the buffer line. Indented code and lists keep their visual
structure across wrapped rows without changing the buffer text.

On narrow windows or deeply indented lines, vibi caps the prefix width so
continuation rows keep room for text.

Change it with `:set bri` / `:set nobri` (|:set|) or in `user_config.rs`
(|config|).

See also: |'wrap'| |'linebreak'| |options|
