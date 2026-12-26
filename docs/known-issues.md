# Known issues

Limits of the current version that are known and accepted for now. Each item names the phase or
task that removes it.

| Issue | Planned fix |
|---|---|
| A blockwise yank is stored as charwise text, so `p` pastes it as lines of text, not as a block. | open |
| A search pattern cannot cross a line break. | — (by design, [ADR 0015](adr/0015-single-line-search.md)) |
| `:g` follows each marked line by the position of its start. If an earlier command deletes a marked line that `:g` has not reached yet, `:g` runs on the line that took its place. | open |
| A count on an insert command (`3ihi<Esc>`) repeats only the typed text, not arrow keys in the session. `.` repeats the full session. | open |
| `.` does not repeat a visual-mode command or a `/` search after an operator. | open |
| In a buffer without a final line break, deleting all text of the last line removes that line (`a⏎b` → `x` on `b` → `a⏎`). | open |
| `.` does not repeat a surround with a tag (`siwt`, `cs"t`): the change happens after the prompt, not in the repeated command. | open |
| A file that is not saved yet has no language server: `didOpen` needs a path. | open |
| `:copen` lists the quickfix items on the message line, not in a window. | Phase 3 |
| The help window shows `\|tag\|` links with their bars and with line numbers; it is a normal buffer that you can edit. | Phase 3 (help styling) |
| `<C-o>` does not go back after `<C-]>` in the help. | open |
| Injections do not cover HTML `style="…"` and `onclick="…"` attributes, or `<script lang="ts">` (it parses as JavaScript). A text over 512 KB has no embedded colors (`docs/syntax.md`). | open |
| A keystroke in a large file with thousands of embedded regions is slow: up to 30 ms at 500 KB (`docs/benchmarks.md`). The injections queries read whole trees. | open |
| SQL uses the SQLite grammar. Postgres `::`, `ILIKE`, `FOR UPDATE SKIP LOCKED` and `sqlc.arg(…)` are local parse errors with no color (ADR 0019). | open |
| `<Up>` and `<Down>` in insert mode cannot put the cursor after the last char of a longer line. | open |
| A message stays on the last row until another message or `<Esc>` replaces it. | Phase 3 (message timeout) |
| Crash recovery works for a panic only. `kill -9`, a power loss, a stack overflow or a fault in the C code of a grammar loses the unsaved text. | open ([ADR 0019](adr/0019-crash-recovery.md)) |
| `dw` on an empty line deletes nothing. Vim deletes the line break. | open |
| A text object in visual mode replaces the selection; it does not extend a selection that is already larger. | open |
| With `:set wrap`, a line that is taller than the window always shows its first row: a cursor past the last row is off the screen. | open |
| Alt keys need "Use Option as Meta key" in the terminal settings. | — (terminal setting) |
| The VT parser in the tests understands only CSI sequences and UTF-8 text, because vibi writes nothing else. | — (by design) |
