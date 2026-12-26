# :write: write the buffer

`:w`, `:w {file}`, `:w!`

Write the buffer to its file, or to {file}. A buffer without a file name
takes {file} as its name. The write is atomic: vibi writes a temporary file
next to the target and renames it, so a crash never leaves half a file.

When |'autoformat'| is on, `:w` formats the buffer before writing. `:w!`
bypasses auto-format.

If the file changed on disk since vibi read it, `:w` refuses; `:w!` writes
anyway.

After |:recover|, `:w` also deletes the recovered copy.

See also: |:wq| |:wall| |:xit| |'autoformat'|
