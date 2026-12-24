# u: undo

`[count]u`

Undo the last [count] changes. One change is what one command did: an
insert session from `i` to `<Esc>`, one `:s`, one `:g`, one code action.
The cursors go back to where they were before the change.

A command that leaves the text as it was, such as `rb` on a `b`, is not a
change. `u` goes to the change before it. |.| still repeats the command.

The history is a tree. A change after an undo starts a new branch, and the
changes that you undid stay in the tree: |g-| and |:undo| go back to them.

See also: |<C-r>| |g-| |g+| |:undo| |.|
