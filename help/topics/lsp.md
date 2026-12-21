# Language servers

vibi starts a language server for a file when one is installed for its
language: rust-analyzer, typescript-language-server, gopls, basedpyright or
pyright, clangd, lua-language-server, marksman, taplo, the vscode json,
css and html servers, bash-language-server, ruby-lsp or solargraph.
`vibi --health` shows which ones it finds (|--health|).

ruby-lsp needs a `Gemfile.lock` next to the `Gemfile` of the project.

The files of one project share one server. It starts in the project
root of the file (see |<Space>f|). In a monorepo, a sub-project gets its
own server: if the project root has no `Cargo.toml`, `Gemfile`,
`package.json` or other marker of the server, the nearest directory
above the file with a marker is the root.

|gd|          go to the definition         |gD|   the declaration
|gy|          the type definition          |gI|   the implementation
|gr|          the references, in a picker (|quickfix|)
|K|           documentation in a popup
|<Space>r|    rename in all files
|<Space>a|    code actions
|<Space>i|    toggle inlay hints temporarily (|'inlayhints'|)
|:format|     format the buffer            |gq|   format a range
|]d| |[d|     the next, previous diagnostic
|i_<C-x><C-o>|   completion; it also opens as you type
|i_<C-k>|     the signature of the call

Diagnostics show as `●` in the gutter; the message line shows the one
under the cursor.

When a server does not work: |:lsp-log| shows its log, |:lsp-restart|
restarts it, |:lsp-stop| stops it. A file needs a name for a server.
