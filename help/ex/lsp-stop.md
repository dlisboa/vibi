# :lsp-stop: stop language servers

`:lsp-stop [name]`

Stop the language servers of this buffer, or only the named server. A
stopped server does not start again for this buffer until |:lsp-start|.
With no server running, a message says so.

See also: |lsp|
