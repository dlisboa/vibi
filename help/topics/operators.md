# Operators

An operator acts on the text of a motion or a text object:
`{operator}{motion}`. A count before the operator and a count before the
motion multiply: `2d3w` deletes six words. The operator key twice acts on
whole lines: `dd`, `yy`, `>>`, `gUU`.

|d|     delete                 |c|     change (delete, then insert)
|y|     yank                   |g~|    toggle case
|gu|    lowercase              |gU|    uppercase
|>|     indent                 |<lt>|  dedent
|=|     reindent               |!|     filter through a shell command
|gq|    format with the language server, or reflow lines

In normal mode, `s` is the surround operator: `siw)`. After `d` or `c`,
the key `s` starts a surround command: `ds"`, `cs"'` (|surround|).

With several cursors, the operator acts at each cursor, as one undo step
(|multicursor|). A case or indent operator that changes nothing at any
cursor makes no undo step.
