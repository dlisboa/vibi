# Language servers

vibi attaches every configured language server installed for a file's
language. Servers in the same `fallback_group` are alternatives (for
example basedpyright or pyright, and ruby-lsp or solargraph). Servers
without a group run concurrently (for example an LSP plus a linter or
formatter). `vibi --health` shows which ones vibi finds (|--health|).

ruby-lsp needs a `Gemfile.lock` next to the `Gemfile` of the project.

The files of one project share each server. It starts in the project root
of the file (see |<Space>f|). In a monorepo, a sub-project gets its own
server: if the project root has no `Cargo.toml`, `Gemfile`, `package.json`
or other marker of the server, the nearest directory above the file with a
marker is the root.

Single-response requests (`gd`, `K`, `<Space>r`, `:format`, `<C-k>`) go to
the first server that advertises the capability. Multi-result requests
(`gr`, `<Space>a`, `<Space>s`, completion) merge results from every capable
server. Diagnostics merge per server.

|gd|          go to the definition         |gD|   the declaration
|gy|          the type definition          |gI|   the implementation
|gr|          the references, in a picker (|quickfix|)
|K|           documentation in a popup
|<Space>r|    rename in all files
|<Space>a|    code actions
|:format|     format the buffer            |gq|   format a range
|]d| |[d|     the next, previous diagnostic
|i_<C-x><C-o>|   completion; it also opens as you type
|i_<C-k>|     the signature of the call

Diagnostics show as `●` in the gutter; the message line shows the one
under the cursor.

When a server does not work: |:lsp-log| shows its log, |:lsp-restart|
restarts it, |:lsp-stop| stops it, |:lsp-start| starts it. Each accepts an
optional server name. A file needs a name for a server.
