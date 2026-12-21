# :lsp-start: start language servers

`:lsp-start [name]`

Start the language servers of this buffer, or only the named server. Use it
after |:lsp-stop|, or after a server that failed to start. If all matching
servers are running already, a message says so. If the buffer has no
matching server, or the program is not on `PATH`, the command fails with a
message (|:lsp-log| and `vibi --health` tell more).

See also: |:lsp-restart| |:lsp-stop| |lsp|
