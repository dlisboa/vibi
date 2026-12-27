# :xit: write if modified, then quit

`:x`, `:x!`

Write the buffer only if it has unsaved changes, then quit. The file on
disk does not change when there is nothing to write. When |'autoformat'|
is on and the buffer is modified, `:x` formats before writing; `:x!`
bypasses auto-format.

See also: |:wq| |'autoformat'|
