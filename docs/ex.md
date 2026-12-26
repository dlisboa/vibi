# Ex commands

Code: `src/commands/ex/`. The generated list of all commands is
[reference/ex-commands.md](reference/ex-commands.md).

## The parts of a line

```
:'<,'>s/foo/bar/g
 └─┬─┘└┬┘└──┬───┘
 range name  args          (and an optional ! after the name)
```

`ex::execute` does this:

1. `range::split` finds where the range text ends. It must skip patterns (`/a,b/`), because a pattern
   can hold any char.
2. `range::evaluate` turns the range text into a `LineRange` (lines counted from 0, both ends
   included).
3. `parser::parse_command` reads the name (letters and `-`, or one of `&` `>` `<`), the `!` and the
   arguments.
4. `find` selects the command with the rule from ADR [0005](adr/0005-ex-names-plus-readable-aliases.md).
5. The command runs with `ExArgs { bang, args, range }`. `ExArgs::lines` gives the range, or the
   cursor line if there is none.

A range alone (`:42`, `:$`, `:'a`) goes to the last line of the range and adds a jump.

## Ranges

| Address | Line |
|---|---|
| `N` | line N |
| `.` | the cursor line |
| `$` | the last line |
| `'x` | the line of mark x (`'<` and `'>` are the last visual selection) |
| `/pat/` | the next line that matches, after the cursor line (wraps) |
| `?pat?` | the previous line that matches |
| `+N` `-N` | an offset; without a base, from the cursor line |

`%` is all lines. `a,b` is from `a` to `b`. `a;b` first sets the cursor line to `a`, so `:2;+1` is
lines 2 and 3. A backward range is swapped. A line past the end is the last line.

`:` in a visual mode opens the command line with `'<,'>`: leaving visual mode sets the marks `<`
and `>`.

## `:s`

`:[range]s/pattern/replacement/[flags]`. The delimiter is the first char after `s`. Details are in
`src/commands/ex/substitute.rs`.

| Flag | Meaning |
|---|---|
| `g` | all matches in each line |
| `i` / `I` | ignore / match case (instead of smartcase) |
| `c` | ask for each match: `y` replace, `n` skip, `a` all the rest, `l` this one and stop, `q` or `<Esc>` stop |
| `n` | count the matches only |

| In the replacement | Means |
|---|---|
| `&`, `\0` | the whole match |
| `\1` … `\9` | a group |
| `~` | the previous replacement |
| `\r`, `\n` | a line break |
| `\u` `\l` | upper or lower case for the next char |
| `\U` `\L` … `\E` | upper or lower case up to `\E` (or the end) |

How it runs:

1. `plan` finds the matches line by line and expands the replacement for each. The result is a list
   of `Edit`s with absolute char positions.
2. Without `c`, `apply` applies all edits as one `ChangeSet::from_edits`. One `u` undoes the whole
   substitute.
3. With `c`, the edits go to `Editor::confirm`. `App::confirm_key` asks for each one, then applies the
   accepted edits as one changeset.

An empty pattern uses the last search. `:s` sets the last search, so `n` finds the pattern. `:s`
without arguments repeats the last substitute without its flags; `:&&` keeps the flags; `&` in normal
mode is `:s` on the cursor line.

## Line commands

| Command | Aliases | Action |
|---|---|---|
| `:[range]d [x]` | `:delete-lines` | delete lines, into register `x` |
| `:[range]y [x]` | `:yank-lines` | yank lines |
| `:[range]m N` | `:move-lines` | move lines below line N; `0` is the top |
| `:[range]t N`, `:co N` | `:copy-lines` | copy lines below line N |
| `:[range]j` | `:join-lines` | join lines |
| `:[range]>`, `:[range]<` | `:indent`, `:dedent` | one indent level for each `>` or `<` |
| `:[range]reflow [width]` | `:gq` | reflow prose, comments, blockquotes and lists to `width`, `text_width`, or 80 (default range: paragraph or comment block around the cursor) |
| `:[range]norm keys` | | run normal-mode keys on each line |
| `:[range]g/pat/cmd` | | run `cmd` on each line that matches (default range: all lines) |
| `:[range]v/pat/cmd`, `:g!` | | run `cmd` on each line that does not match |

## Requests: `:normal` and `:g`

An ex command gets only the `Editor`. `:normal` must send keys through the app (insert mode, dot
repeat and macros live there), and `:g` must run other ex commands. So these two commands push an
`ExRequest` to `Editor::ex_requests`, and `App::run_ex` runs the requests after the command
(`src/app/ex_requests.rs`):

```mermaid
sequenceDiagram
  participant A as App::run_ex
  participant X as ex::execute
  participant E as Editor
  A->>X: ":g/a/d"
  X->>E: tracked = start of each line that matches
  X->>E: push ExRequest::Global { command: "d" }
  A->>E: take the requests
  loop each tracked position
    A->>E: cursor to the line of the position
    A->>A: run_ex("d")
    Note over E: Document::apply maps all tracked positions
  end
  A->>E: clear tracked, end the undo step
```

`:g` keeps its lines as positions in `Document::tracked`. Every edit maps them, as it maps the marks,
so when `:g/a/d` deletes a line, the positions of the lines below it move up with their text. The
whole `:g` is one undo step: the history now has nested steps, so an inner command such as `J` that
opens and closes its own step joins the `:g` step.

`:normal` sends the keys, then ends an unfinished mode as `<Esc>` would: `:norm A;` leaves insert mode
after the `;`.

### Format on save (`:w`, `:wq`, `:x`, `:wa`, `:wqa`)

When `:set autoformat` (`Options::auto_format`) is on, `:w`, `:wq`, `:x` and `<C-s>` format the
buffer before writing. An external formatter from `cfg.formatters` runs synchronously (and also
runs for `:wa` and `:wqa`). Without an external formatter, `:w`, `:wq` and `:x` push
`ExRequest::FormatAndSave` so `App` requests LSP formatting, applies the reply if unchanged, and
then writes (with a 2-second timeout fallback). Adding `!` (`:w!`, `:wq!`, `:x!`, `:wa!`, `:wqa!`)
bypasses auto-format. See [configuration.md](configuration.md#formatters) and
[lsp.md](lsp.md#format-on-save).

## Shell commands

Code: `src/commands/ex/shell.rs`, `src/app/ex_requests.rs`.

| Command | Action |
|---|---|
| `:!cmd` | run `cmd` |
| `:{range}!cmd` | filter: send the lines to `cmd` on stdin, replace them with its stdout |
| `!{motion}`, `!!` | open the command line with the lines as the range (`:.!`, `:3,5!`) |
| `:r !cmd` | insert the output of `cmd` below the cursor line |
| `:r file` | insert a file below the cursor line |
| `:sh cmd` | run `cmd` in the background and show its output in a popup (see below) |
| `:suspend` | suspend vibi to the parent shell (aliases `:sus`, `:stop`; also `<C-z>`) |

Commands run with `$SHELL -c` (`/bin/zsh` if `SHELL` is not set). In a command, `%` is the path of the
current file, in single quotes, and `\%` is a literal `%`. `{filepath}` is the same as `%`;
`{filedir}` and `{filename}` are the directory and the name with extension. `expand` in
`src/commands/ex/shell.rs` does this for `:!`, `:r !` and `:sh`, before the shell runs. A `{` that
does not start one of these names stays (`{a,b}`, `${HOME}`), and `\{` is a literal `{`. With no
file, `%` is empty and a named variable gives `E499`. A filter that exits with an error does
not change the buffer; its stderr is the message (`E485`). A filter is one undo step. Line N of the
output replaces line N of the input (`filter_edits`), so a mark stays on its line number. The
output always ends with a line break, also if `cmd` does not print one.

`:!cmd` needs the terminal. The backend decides (`Backend::interactive`):

- **Real terminal.** The command pushes `ExRequest::Shell`. `App::run_shell` pauses the input thread
  (`event::pause_input`), so that the command gets the keys, then calls `Backend::suspend` (the
  restore sequence and the saved termios settings), runs the command, prints
  `Press ENTER to continue`, waits for `<CR>`, calls `Backend::resume` (raw mode, the alternate
  screen, bracketed paste) and draws a full frame.
- **No terminal** (tests, `--headless`). `:!cmd` captures stdout (or stderr if stdout is empty) into
  the message line.

`:suspend` (`:sus`, `:stop`) and `<C-z>` push `ExRequest::Suspend`. In a real terminal,
`App::run_suspend` pauses input, calls `Backend::suspend`, raises `SIGTSTP` (`sys::suspend_self`),
and on `fg` calls `Backend::resume`, refreshes the terminal size, resumes input and draws a full
frame. Without a terminal, it does nothing and shows an information message.

### `:sh cmd`: the output popup

Code: `src/ui/shell_output.rs`, `src/app/shell_job.rs`, `src/job.rs` (`Sink::merged_lines`).

`:sh` does not need the terminal: it pushes `ExRequest::ShellPopup`, and `App::run_shell_popup`
starts a job and pushes a `ShellOutput` layer. The job runs `$SHELL -c cmd` in the project root of
the focused document (`Editor::project_root`). Stdout and stderr share one pipe (`io::pipe`), so
the lines keep the order of writing and the shell can be any shell. The job sends each line as a
`Chunk::Line`, then a `Chunk::Done` with the exit code. After 10000 lines the job kills the command
and sends `Done` with `truncated`.

The popup is modal, like `less`: it follows the end of the output, `j` `k` `<C-d>` `<C-u>` `g` `G`
scroll, and `<Esc>` `q` `<CR>` `<C-c>` close it. Closing drops the `Job`, which kills the shell.
A grandchild process that the shell started can survive the kill; vibi does not use process groups.
`Options::shell_popup` puts the popup in the middle (`Center`) or above the command line
(`AboveCmdline`, full width, at most a third of the screen high). On a screen of 3 rows, the popup is
only a border with its title: there is no row for the output.

## `:set`

Code: `src/commands/ex/set.rs`. `OPTION_SPECS` lists each option with its long and short name and
functions that read and write `Options`. The same table drives `:set`, its completion, and the
options table in [reference/ex-commands.md](reference/ex-commands.md).

| Form | Action |
|---|---|
| `:set nu` / `:set nonu` | turn a bool option on / off |
| `:set nu!`, `:set invnu` | toggle it |
| `:set ts=2` | set a number option |
| `:set ts?`, `:set nu?` | show the value (`tabstop=2`, `nonumber`) |
| `:set` | list the on/off options with their state, one per line, as a multi-line message (`set::bool_listing`) |

The same list, with the defaults, is in [reference/ex-commands.md](reference/ex-commands.md#onoff-options).

Several words can follow one `:set`. An unknown name gives `E518`; a bad number gives `E521`.

`ft` and `filetype` are not in `OPTION_SPECS`. The table holds the global `Options`, and the
filetype belongs to the buffer. `set` gives each word to `filetype::set_word` first:

| Form | Action |
|---|---|
| `:set ft`, `:set ft?` | show `filetype=yaml` (`filetype=` for none) |
| `:set ft=yaml`, `:set filetype=yaml` | the same as `:filetype yaml` |
| `:set ft=` | `E474: Invalid argument: ft=` |

The `:set` listing does not show the filetype.

## `:filetype`

Code: `src/commands/ex/filetype.rs` (the command), `src/editor/filetype.rs` (`Editor::set_filetype`,
`Editor::detect_filetype`, `Editor::filetype_text`). Decision: ADR
[0014](adr/0014-filetype-override.md). Abbreviation `:filet`, alias `:ft`.

| Form | Action |
|---|---|
| `:filetype` | show `filetype=yaml` |
| `:filetype yaml` | set the language of the buffer to `yaml` |
| `:filetype detect` | remove the override: detect the language again with the rules of `Config::filetypes` |

- `language::known_id` checks the id. An unknown id gives
  `E474: Unknown filetype: x (known: c, cpp, css, …)`. `<Tab>` completes `detect` and the known ids.
- `Document::set_language` stores the id and parses the text again. If the text is over
  `syntax::MAX_BYTES`, the message ends with `(too large for syntax colors)`, as the open message
  does. The id is stored all the same: the statusline and the LSP use it.
- A change of language runs `Editor::language_changed`. It clears `View::widen` in each view of
  the buffer, and on a buffer with a path it pushes `ExRequest::Lsp(LspAction::Reattach)`. `:e`
  with a new detected language and a save that gives the buffer its first path run it too.
- The override is per buffer: it is a field of one `Document`. Other buffers, open or opened
  later, keep their detected language.
- The indent defaults of the new language (`language_indent`) apply at once, unless the buffer has
  a detected indent, a `:set` value or an `.editorconfig` value.
- The override is not saved. It stays through edits, undo and `:w`. `:e` loads the file again and
  detects the language again, so it removes the override. `:filetype detect` on a buffer with no
  path gives no language.

## History and completion

Code: `src/commands/cmdline.rs`.

- `<Up>` and `<Down>` go through the history entries that start with the text typed before the first
  `<Up>`. Past the newest entry, the typed text comes back. `:` lines and searches have separate
  histories (`Editor::cmd_history`, `Editor::search_history`), of up to 100 entries. A submitted line
  moves to the end of its history.
- `<Tab>` replaces the word before the cursor with the first match, and `<Tab>` again with the next
  one; `<S-Tab>` goes back. The matches open in a grid above the line (see below). Any other key
  ends the completion.

| Word | Matches |
|---|---|
| the first word | command names and readable aliases (`:vert<Tab>` → `vertical-split`) |
| after `:e`, `:w`, `:sp`, `:vs`, `:r`, `:cd`, `:args` | files and directories (`~` is the home directory; directories end with `/`) |
| after `:b`, `:bd` | the paths of open buffers |
| after `:set` | option names |
| after `:help` | help tags |
| after `:filetype` | filetypes |

### The completion grid

`:l<Tab>` shows every command that starts with `l`, in a grid, as the prompt of Helix does. Code:
`src/core/grid.rs` (the layout), `src/ui/completion_grid.rs` (the drawing),
`src/commands/cmdline.rs` (the keys).

```text
╭─ commands 2/4 ───────────────────────────────────────────────╮
│ ls  lsp-log  lsp-restart  lsp-stop                           │
│ Open the log (stderr) of the language server of this buffer  │
╰──────────────────────────────────────────────────────────────╯
:lsp-log
```

- **Layout.** The matches fill the columns from the top down. Each column is as wide as its longest
  label, plus one cell of padding on each side. `Grid::new` takes the fewest rows with which all
  columns fit on one page, up to 8 rows. With more, the grid has 8 rows and pages of columns, and
  the title says `page 2/4`. A label longer than 30 cells is cut with `…`.
- **Selection.** The selected match has the selection style, and its text is in the command line.
  The part that you typed is bold in each match. The last row of the box shows the documentation of
  the selected match (matches without documentation, such as files, have no such row). The box has
  the width of the longest documentation, so it does not change size when the selection moves.
- **Keys.** `<Tab>`, `<S-Tab>` and `<Down>`, `<Up>` go to the next and the previous match (they
  wrap). `<Right>` and `<Left>` go to the column on the right or on the left, in the same row (in
  the last column, to its last cell). Any other key closes the grid. Without a grid, `<Up>` and
  `<Down>` are the history again.
- **Title.** `commands`, `files`, `buffers`, `help tags`, `options` or `filetypes`, and the number
  of the selected match.
- **Capital aliases.** `:Files`, `:Buffers`, `:Grep` and `:bNext` are there for the habit of Vim
  users. They are not in the grid unless you type a capital.

## Hidden commands

A command can be hidden without deleting its code. `commands::ex::HIDDEN` lists the names. A hidden
command is not in `EX_COMMANDS`, so `find` does not match it (the user gets `E492`), the completion
and the `<Space>:` picker do not offer it, and `:help` and the generated reference do not list it.
`ALL_COMMANDS` still has it, and `docs/reference/ex-commands.md` lists the hidden commands in their
own table. Their help pages are in `help/hidden/`, where no tag reaches them.

To bring a command back: delete its name from `HIDDEN` and move its page back to `help/ex/`. To
remove it for good: delete its code, its page and its name.

Hidden now: `:copen`, `:cnext`, `:cprevious`. The keys `]q` and `[q` still go through the
quickfix list, because they run the command directly, not through the ex line.
