# gc in visual mode: toggle line comment

`gc`

Toggle comment tokens on all lines covered by the visual selection, then
return to normal mode. Works in charwise (`v`), linewise (`V`) and
blockwise (`<C-v>`) visual modes.

If every non-blank selected line is commented (including doc comments
such as `///`, `//!` and `---`), `gc` removes the tokens. Otherwise it
adds them at the common leading indent. Blank lines stay untouched. The
first non-blank line selects the language of the tokens (|gcc|).

See also: |gcc| |visual| |u|
