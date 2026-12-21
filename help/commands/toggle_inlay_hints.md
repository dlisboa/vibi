# <Space>i: toggle inlay hints temporarily

`<Space>i`

Flip inlay-hint visibility without changing |'inlayhints'|.

- When `'inlayhints'` is off, `<Space>i` shows hints until you press
  `<Space>i` again or `<Esc>`.
- When `'inlayhints'` is on, `<Space>i` hides hints until you press
  `<Space>i` again or `<Esc>`.

An explicit `:set inlayhints` or `:set noinlayhints` clears the override.

See also: |lsp| |'inlayhints'|
