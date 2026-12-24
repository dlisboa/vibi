# :cd: change the directory

`:cd {dir}`, `:cd`

Change the working directory of vibi to {dir}, or to the home directory.
Relative file names in later commands start from it. An open buffer
keeps its file: |:w| writes to the same file as before. The project root
of an open file does not change (see |<Space>f|). A buffer with no file
finds its root from the new directory.

See also: |:pwd|
