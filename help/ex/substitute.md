---
tags: :s/
---
# :substitute: replace matches

`:[range]s/{pattern}/{replacement}/[flags]`

Replace the matches of {pattern} in [range] (the cursor line by default)
with {replacement}. Patterns can cross line breaks inside [range]. The
first char after `s` is the delimiter: `:s#a/b#c#` works. An empty
{pattern} uses the last search. `:s` alone repeats the last `:s` without
its flags.

Flags:

- `g`: all matches in each line, not only the first one
- `i`, `I`: ignore case, match case (instead of smartcase)
- `c`: ask for each match: `y` yes, `n` no, `a` all the rest, `l` this one
  and stop, `q` or `<Esc>` stop
- `n`: only count the matches

In {replacement}: `&` or `\0` is the whole match, `\1` to `\9` a group,
`~` the previous replacement, `\r` or `\n` a line break, `\u` and `\l`
change the case of the next char, `\U` and `\L` up to `\E`.

The pattern syntax is in |search|. The whole `:s` is one undo step.

Example: `:%s/\bfoo\b/bar/g` replaces each word `foo` in the file.

See also: |:&| |&| |:global| |ranges|
