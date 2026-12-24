# :filetype: the filetype of the buffer

`:filetype`, `:filetype {id}`, `:filetype detect`

Show or set the filetype (the language) of the current buffer. The
filetype selects the syntax colors, the tree for |<C-9>| and |<C-0>|,
the syntax text objects, the indent defaults, the comment tokens of
|gcc| and the language server. Other buffers do not change.

Parts of a file can be in another language: `<script>` in HTML, a fence
in Markdown. vibi finds them itself. Comments, indent and the syntax text
objects use the language at the cursor. The language server and the
statusline use the filetype of the buffer.

- `:filetype`: show the filetype, as `filetype=yaml`
- `:filetype {id}`: set it. `<Tab>` completes the ids
- `:filetype detect`: remove the override and detect it again

`:set ft={id}` and `:set filetype={id}` do the same (|'filetype'|).

A file extension is also a name: `sh`, `bash`, `js`, `ts`, `py`, `rs`,
`rb`, `yml`, `md`. vibi stores and shows the full id, so `:set ft=sh`
gives `filetype=shellscript`.

Example: `deploy.yaml.tpl` is YAML with template strings. vibi does not
know the extension `.tpl`, so the file has no colors.

    :filetype yaml

For each such file, add a rule to `user_config.rs` (|config|):

    cfg.filetypes.add(".yaml.tpl", "yaml");

The override stays through edits, undo and `:w`. It is not saved. `:e`
loads the file again and detects the filetype again, so it removes the
override. On a buffer with no file, `:filetype detect` gives no
filetype.

A change of filetype closes the buffer on its language server and opens
it on the server of the new filetype, if one exists.

An unknown id is the error E474, with the list of known ids. A file over
5 MB gets the filetype, but no syntax colors.

This is not the Vim command `:filetype on`. vibi has no such switch.

See also: |'filetype'| |:set| |:e|
