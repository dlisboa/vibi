# :reflow: hard-wrap prose and comments

`:[range]reflow [width]`

Reflow lines to `width` screen cells, |'textwidth'|, or 80 when both are
unset. Without `[range]`, reflow the paragraph or comment block around the
cursor.

Reflow preserves leading indentation, comment prefixes (`//`, `///`, `//!`,
`#`, `--`), blockquotes (`> `), and Markdown lists (`- `, `* `, `+ `,
`1. `). Long words stay intact. Fenced code blocks and Markdown headings
stay unchanged.

See also: |gq| |'textwidth'| |'autowrap'|
