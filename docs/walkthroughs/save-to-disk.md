# Walkthrough: a save (`:w<CR>`)

This walkthrough follows `:w<CR>` from the command line to the file on disk. It starts after the
keys reach `App` (see [movement-key.md](movement-key.md) for the path from stdin).

The start state: the file `notes.txt` is open, with the text `bc\n`, and the buffer is modified
(`[+]` in the status line). At the end, the file holds `bc\n`, the message line shows
`"notes.txt" 1L, 3B written`, and `[+]` is gone.

```mermaid
sequenceDiagram
  participant A as App
  participant L as cmdline
  participant X as ex::execute
  participant F as files::write
  participant D as Document::save
  participant FS as file system
  A->>L: ':' → open(':')
  A->>L: 'w' → handle_key → Continue
  A->>L: <CR> → handle_key → Submit(':', "w")
  A->>X: execute(editor, "w")
  X->>X: parse → ParsedEx { name: "w" }, find("w") → write
  X->>F: write(editor, ExArgs { bang: false, args: "" })
  F->>D: save(None, force = false)
  D->>D: changed_on_disk? no
  D->>D: disk_text: chunks, final newline, line ending
  D->>FS: write notes.txt.vibi-tmp, fsync, copy permissions
  D->>FS: rename notes.txt.vibi-tmp → notes.txt
  D->>D: mark_saved, store mtime
  D-->>F: "\"notes.txt\" 1L, 3B written"
  F->>A: set_info(message)
```

## Step by step

### 1. Open the command line

`:` is bound to the command `cmdline::open_ex`. `src/commands/cmdline.rs:open` sets
`Editor::mode` to `Command` and resets `Editor::cmdline` with the prefix `:`. The last row now
shows the command line, and the cursor shape is a bar.

### 2. Type and submit

In command-line mode, `src/app.rs:command_key` sends each key to
`src/commands/cmdline.rs:handle_key`. `w` is a plain char, so it is inserted at the cursor of the
line. `<CR>` returns `Outcome::Submit(':', "w")`. `leave_cmdline` sets the mode back to `Normal`,
and `submit_cmdline` calls `src/commands/ex/mod.rs:execute` through `App::run_ex`.

### 3. Parse and find the command

`src/commands/ex/parser.rs:parse` splits the line into a range (digits), a name (letters and `-`),
a `!`, and the arguments. For `w` the result is `ParsedEx { name: "w", bang: false, args: "" }`.

`src/commands/ex/mod.rs:find` applies the rule from ADR [0005](../adr/0005-ex-names-plus-readable-aliases.md):
the name is equal to an alias, or `abbrev` is a prefix of the name and the name is a prefix of
`name`. `"w"` starts with the abbreviation `"w"`, and `"write"` starts with `"w"`, so the command
is `write`. `:wri`, `:write` give the same command. `:write-quit` matches the alias of `wq`.

`run` then checks that the command accepts `!` and arguments if they are present (else `E477` or
`E488`), and calls the command function.

### 4. Format on save (optional) and `Document::save`

`files::write` calls `src/commands/ex/files.rs:write_command`. It checks `src/editor/document.rs:check_save`
first so an unnamed buffer or a file changed on disk fails before formatting runs.

When `Options::auto_format` is on and `!` is not given (`:w!` bypasses auto-format):

- **External formatter.** If `cfg.formatters` has a `FormatterSpec` for the file's language and
  `spec.should_auto_format(options.auto_format)` is true, `src/commands/format.rs:format_doc`
  pipes the buffer to stdin and replaces the changed range as one undo step. On failure, the
  buffer stays intact, the file is still written, and stderr appears as an error.
- **Language server.** Otherwise, if the document has a language server, `write_command` pushes
  `ExRequest::FormatAndSave`. `src/app/lsp_features.rs:run_format_and_save` syncs pending changes
  and requests `textDocument/formatting`. `LspState::pending_save` holds the `SaveRequest` until
  the reply, a 2-second timeout, or the end of the server.

Each case ends in `src/commands/ex/files.rs:finish_save`: at once without a format or after an
external formatter, else when the wait ends. It calls `src/editor/save.rs:save_doc`, which calls
`src/editor/document.rs:save_with_options` with `path: None` and `force: false`. Then it shows the
message, and closes the window for `:wq` or `:x`.

### 5. Check the file on disk

`save` takes the document's own path. Because the target is the document's own file and `force`
is false, it calls `changed_on_disk`: if the modification time on disk is newer than the time
stored at the last read or save, another program changed the file. Then `save` stops with
`WARNING: The file has been changed since reading it!!! (add ! to override)`, and `:w!` skips the
check.

### 6. Build the text for disk

`disk_text_with` builds the bytes, applying the buffer's `.editorconfig` when `editorconfig` is on:

1. Append the rope chunks to one `String` (`Rope::chunks`).
2. **Trailing whitespace.** If `.editorconfig` sets `trim_trailing_whitespace = true`, strip trailing
   spaces and tabs from each line. After the write succeeds, `trim_trailing_in_place` applies the
   same minimal edits to the rope and clamps the cursors.
3. **The final line break.** Use `insert_final_newline` from `.editorconfig` if set, else
   `had_final_newline`. When true, add `\n` if the non-empty text does not end with one. When
   `insert_final_newline = false`, remove a trailing `\n`. A new buffer counts as "ended with `\n`"
   when `.editorconfig` does not override it.
4. **The line ending.** In the rope, the text is always LF. `line_ending::apply` converts it to
   `end_of_line` from `.editorconfig`, or else the file's detected `LineEnding` (LF, CRLF or CR).
5. **UTF-8 BOM.** If `.editorconfig` sets `charset = utf-8-bom`, prepend `\u{feff}` if absent.

### 7. Write atomically

`write_atomic` never writes into the target file itself:

1. Create `notes.txt.vibi-tmp` in the same directory and write all bytes to it.
2. `sync_all` (`fsync`): the bytes are on the disk before the next step.
3. Copy the permissions of the old file, so an executable script stays executable.
4. `rename` the temporary file over `notes.txt`. On the same file system, a rename is atomic:
   another program sees either the old file or the new file, never a half-written file.

If a step fails, `write_atomic` removes the temporary file and returns the error.

### 8. Mark the buffer as saved

`save` calls `mark_saved`: the document stores `History::revision()` as its saved revision. Then
`is_modified()` is false, and the status line drops `[+]`. A revision is a node of the undo tree,
and its number is unique (see [rope.md](../rope.md) §7.1). An undo to an older state after the save
makes the buffer modified again, and a redo (or `g+`) back to the saved revision makes it not
modified.
`save` also stores the new modification time, for the check in step 5 of the next save.

If the user loaded text from a crash with `:recover`, `Document::finish_save` deletes the recovery file now
(see [terminal.md](../terminal.md#crash-recovery)).

A buffer with no path (a new buffer) takes the path of `:w path`. A `:w other.txt` on a buffer that
has a path writes a copy and does not change the buffer's path or its modified state.

When a save gives a buffer its first path, `files::detect_language` detects the language from the
new path, if the buffer has no language yet. A language that the buffer has, also one that
`:filetype` set, stays: `:filetype json`, then `:w x.txt` keeps `json`. A new language runs
`Editor::language_changed`: the widen stacks are cleared, and the buffer can now get a language
server (see [lsp.md](../lsp.md) §5).

### 9. The message

`save` returns `"notes.txt" 1L, 3B written`: the line count and the byte count of the text on disk.
`files::write` puts it on the message line with `set_info`. The next frame draws it.

## Failures

Each failure is a message. The buffer does not change, and it stays modified.

| Failure | Message | Buffer |
|---|---|---|
| no path (`:w` on a new buffer) | `E32: No file name` | unchanged |
| the file changed on disk | `WARNING: The file has been changed since reading it!!! (add ! to override)` | unchanged; `:w!` writes |
| the directory does not exist | `"/x/y.txt" E212: Can't open file for writing: No such file or directory (os error 2)` | unchanged |
| permission denied | `"…" E212: Can't open file for writing: Permission denied (os error 13)` | unchanged |
| disk full | `"…" E212: Can't open file for writing: No space left on device (os error 28)` | unchanged; the old file is intact, because only the temporary file was written |

## Related commands

| Command | Aliases | What it does |
|---|---|---|
| `:w [file]` | `:write` | Write, as above. `:w!` overrides disk changes and bypasses auto-format. |
| `:wq` | `:write-quit` | Write, then quit. |
| `:x` | `:exit`, `:write-quit-if-modified` | Write only if modified, then quit. |
| `:q` | `:quit` | Quit. Refuse with `E37` if modified, unless `:q!`. |
| `:qa` | `:quit-all` | Quit. Refuse if any buffer is modified, unless `:qa!`. |
| `:e [file]` | `:open` | Open a file, or reload the current file. Refuse with `E37` if modified, unless `:e!`. A reload detects the language again and removes a `:filetype` override. |
| `:recover` | | Load the unsaved text from a crash. `:recover!` deletes it. |
| `:filetype [id]` | `:ft` | Show or set the language of the buffer. A save keeps it. |

## Where the code is

| Step | Code |
|---|---|
| command line | `src/commands/cmdline.rs:open`, `src/commands/cmdline.rs:handle_key` |
| dispatch | `src/app.rs:command_key`, `src/commands/ex/mod.rs:execute` |
| parse and match | `src/commands/ex/parser.rs:parse`, `src/commands/ex/mod.rs:find` |
| save | `src/editor/document.rs:save`, `src/editor/document.rs:save_with_options`, `src/editor/document.rs:write_atomic` |
| read | `src/editor/document.rs:open`, `src/editor/editorconfig.rs:load`, `src/editor/mod.rs:open_path` |
