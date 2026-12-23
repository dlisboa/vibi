# :recover: get unsaved text back after a crash

`:recover`, `:recover!`

If vibi crashes, it saves the text of each buffer that has unsaved
changes, then prints the names in the shell. It does not write to your
files. When you open such a file again, the message line offers the text.

- `:recover`: replace the text of the buffer with the recovered text.
  `u` goes back to the text of the file. |:write| keeps the recovered
  text and deletes the copy.
- `:recover!`: delete the copy. If an older crash left a copy too, vibi
  offers that one next.

The copy stays until one of these commands removes it, so you can quit
and decide later. The change that caused the crash is not in the copy.

A buffer without a file name has no file to open again. The message in
the shell gives the path of its copy: open that path.

The copies are in `~/Library/Application Support/vibi/recovery`. Only you
can read them.

This works when vibi itself fails. It does not work after `kill -9` or a
power loss.

See also: |:write| |:edit| |buffers|
