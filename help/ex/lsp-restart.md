# :lsp-restart: restart language servers

`:lsp-restart [name]`

Stop and start again the running language servers of this buffer, or only
the named server. Use it after a server crash, or after you change the
project settings of a server.

With no server running for this buffer (for example after |:lsp-stop|),
the command fails with a message and starts nothing. Use |:lsp-start|.

See also: |:lsp-start| |:lsp-stop| |lsp|
