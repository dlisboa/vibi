# v: charwise visual mode

`v`

Start charwise visual mode: the selection goes from the start position to
the cursor, both included. Motions move the cursor; an operator acts on
the selection at once. `v` again leaves visual mode; `V` or `<C-v>`
switches the kind.

|l| and |$| go one place past the last char, to the line break. The
selection then includes the line break: `v$d` deletes it, `v$hd` does not.
The line break at the end of the last line always stays.

See also: |visual| |V| |<C-v>| |gv|
