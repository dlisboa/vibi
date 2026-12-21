# <Space>r: rename a symbol

`<Space>r`

Ask for a new name in the prompt `rename: <word>`, then rename the symbol
under the cursor in all files, as the language server says. Files that are
not open are loaded (not shown) and changed; write them with |:wall|.
File create, rename and delete operations from the server apply on disk.

See also: |lsp|
