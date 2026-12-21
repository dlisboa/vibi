# :lsp-log: the language server log

`:lsp-log [name]`

Open the log of a language server of this buffer: its stderr, in
`~/Library/Logs/vibi/lsp-<name>.log`. Without `name`, vibi opens the log of
the first attached server and lists any other attached servers. Look here
when a server exits or does not work. The log buffer is not modifiable
(|buffers|).

See also: |lsp| |--health|
