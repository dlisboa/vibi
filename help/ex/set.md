# :set: options

`:set {option}`, `:set no{option}`, `:set {option}!`,
`:set {option}={value}`, `:set {option}?`, `:set`

Change or show an option. Several can follow one `:set`:
`:set nu ts=2`.

- `:set nu`, `:set nonu`: turn an on/off option on or off
- `:set nu!`, `:set invnu`: toggle it
- `:set ts=2`: set a number
- `:set ts?`: show the value
- `:set`: list all on/off options and whether each is on or off

Options set with `:set` last until vibi ends. |'tabstop'| and |'expandtab'|
apply to the current buffer and override per-language defaults. To change
defaults, edit `user_config.rs` (|config|). See |options| for the full list.
