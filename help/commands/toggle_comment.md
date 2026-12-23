# gcc: toggle line comment

`[count]gcc`

Toggle comment tokens on [count] lines from the cursor. The buffer
language selects the tokens: `//` (Rust, JS, TS, Go, C, C++), `#`
(Python, Ruby, shell, Fish, TOML, YAML, Dockerfile), `--` (Lua, SQL),
`/* ... */` (CSS) and `<!-- ... -->` (HTML, Markdown).

In a file with more than one language (CSS and JavaScript in HTML, a
fence in Markdown), the language at the line selects the tokens. A block
of adjacent lines takes the tokens of its first non-blank line, so a
`<script>` tag and its body get HTML comments together.

If every non-blank line in the range is commented (including doc comments
such as `///`, `//!` and `---`), `gcc` removes the tokens. Otherwise it
adds them at the common leading indent. Blank lines stay untouched.

All lines change in one undo step, and `.` repeats the command. With
several cursors, each cursor toggles its lines.

See also: |v_gc| |u| |.|
