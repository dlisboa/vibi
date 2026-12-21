# 'inlayhints': LSP inlay hints

`'inlayhints'` `'ih'`, on/off, default off

Show inline type and parameter hints from the language server. The server
must advertise `inlayHintProvider`.

Change it with `:set inlayhints` (|:set|) or `cfg.options.inlay_hints` in
`user_config.rs` (|config|). Setting this option clears any temporary
|<Space>i| override.

Use |<Space>i| to peek or hide hints temporarily without changing this
option.

See also: |options| |lsp| |<Space>i|
