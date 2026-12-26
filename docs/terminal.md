# The terminal layer

Code: `src/term/`. vibi does not use `crossterm` or `termion` (ADR
[0002](adr/0002-hand-written-terminal-layer.md)). It supports only macOS, so the layer is small:

| File | Job |
|---|---|
| `sys.rs` | FFI to libc: `tcgetattr`, `tcsetattr`, `cfmakeraw`, `ioctl`, `poll`, `read`, `signal`, `raise`, `isatty`. The only `unsafe` code in `term`. |
| `raw.rs` | `RawMode` guard, `restore_terminal`, the panic hook. |
| `escape.rs` | Each escape sequence that vibi writes. |
| `decode.rs` | `Decoder`: stdin bytes → `KeyEvent`, `Paste`, focus events. |
| `keytest.rs` | `vibi --keytest`: print each decoded key. |
| `backend.rs` | `Backend`: write one frame (Task 1.6). |

## Start-up and exit

`app::run_in_terminal` starts the editor in the terminal. `main.rs` calls it for `vibi [-O | -o] [FILE ...]`.

1. Check that stdin and stdout are terminals (`sys::is_tty`). If not, exit with an error.
2. `raw::install_panic_hook`, with `editor::recovery::rescue`.
3. `RawMode::enable`.
4. `raw::enter_screen`: the alternate screen, bracketed paste, and the key, focus and color scheme
   reports.
5. Read the size with `sys::terminal_size`. Some ptys report 0 × 0 when no size is set; then the
   size is 80 × 24.
6. Start the input thread (`event::spawn_input_thread`) and run `App::run`. On `Event::Resize`,
   the backend reads the size again (`Backend::refresh_size`).
7. On exit: `raw::restore_terminal`, then the `RawMode` guard restores the termios settings.

## Raw mode

`RawMode::enable` saves the termios settings of stdin and applies `cfmakeraw`, with `VMIN = 1` and
`VTIME = 0`. vibi then gets each byte at once, with no echo and no line editing. `Ctrl-C`,
`Ctrl-Z` and `Ctrl-S` arrive as keys, not as signals. Output processing is off, so vibi writes `\r\n`
itself where it needs a line break.

### Restore on exit and on panic

The release profile uses `panic = "abort"`. A panic does not unwind, and `Drop` does not run.
Thus `install_panic_hook` adds a hook that runs these steps on the thread that panics:

1. `rescue` saves the unsaved text ([Crash recovery](#crash-recovery)). It is first, so a terminal
   that is gone or blocked cannot stop it.
2. `restore_terminal` writes the restore sequence (see the table below) and applies the saved termios
   settings. It is safe to call more than once.
3. The previous hook prints the panic message.
4. The hook prints the report of `rescue`: each buffer, and how to get its text back.

Then the process aborts.

### Crash recovery

Code: `src/editor/recovery.rs`. Decision: ADR [0019](adr/0019-crash-recovery.md).

```mermaid
flowchart LR
  event["App::run: one event"] --> snap["recovery::snapshot"]
  snap --> store["SNAPSHOT: unsaved buffers"]
  store -->|panic on any thread| rescue["recovery::rescue"]
  rescue --> file["recovery/{hash}-{ms}-{name}"]
  file -->|next open of the file| offer["Document::recovery, the offer"]
  offer --> load[":recover, then :w"]
  offer --> drop[":recover!"]
```

- The hook cannot use the `Editor`: the thread that panics can have it borrowed, and its state can
  be half changed. It reads `SNAPSHOT`, a copy from the end of the last event. The changes of the
  event that panics are not in it. A macro is one event.
- A copy is cheap, because a clone of a rope shares its nodes. Only buffers with
  `Document::has_unsaved_text` are copied. `is_modified` is not sufficient: it is false during the
  first insert session.
- `rescue` holds the lock of `SNAPSHOT` until all files are written. If a second thread panics, it
  waits, and its abort does not stop the save.
- A recovery file is never the user's file. Its name has a hash of the real path of the user's
  file, so a symlink and a relative path find it. The time in the name keeps the files of two crashes
  apart. The mode is `0600`.
- `Editor::read_doc` calls `recovery::offer`, for an open and for `:e`. The newest file is offered.
- `:recover` applies the text as one undo step and sets `Recovery::loaded`. `Document::finish_save`
  then deletes the file. A save without `:recover` keeps it. If vibi panics after `:recover`, the new
  file replaces the loaded one.
- After a normal quit, `App::run` clears the snapshot.
- `Editor::recovery_dir` is `None` in `--headless` and in the test harness. Then nothing is saved or
  offered.

### Suspend and resume

`<C-z>` (normal and visual mode) and `:suspend` (`:sus`, `:stop`) push `ExRequest::Suspend`.
`App::run_suspend` (`src/app/ex_requests.rs:run_suspend`) runs these steps on an interactive
backend:

1. Call `event::pause_input(true)` so the input thread does not read stdin while suspended.
2. Call `Backend::suspend` to write the restore sequence and restore the saved termios settings.
3. Call `Backend::stop_process`, which calls `sys::suspend_self` (`src/term/sys.rs:suspend_self`).
   `suspend_self` resets `SIGTSTP` to `SIG_DFL`, calls `raise(SIGTSTP)`, and restores the previous
   signal disposition after `SIGCONT`.
4. When the shell resumes vibi (`fg`), call `Backend::resume` to re-enter raw mode, the alternate
   screen, bracketed paste, key reporting, focus/scheme events and mouse reporting.
5. Call `Backend::refresh_size` to pick up any terminal resize that happened while suspended, call
   `event::pause_input(false)`, clear `App::prev` to force a full frame redraw, refresh git
   branches, and query the terminal background color.

Without an interactive terminal (`TestBackend`, `--headless`), `App::run_suspend` does not send
`SIGTSTP` and shows an information message instead.

## Input

### Read without a buffer

`std::io::stdin()` has an internal buffer of 8 KB. Bytes in that buffer are not visible to `poll`.
Then `poll` blocks, although input is ready. The input loop uses `sys::poll_readable` and
`sys::read_fd`, which call `poll` and `read` on fd 0 with no buffer between them.

### The Esc timeout

The Esc key sends one byte, `0x1b`. An Alt key and all escape sequences also start with `0x1b`.
After a lone `0x1b`, the decoder cannot know which one it is. It waits:

```mermaid
sequenceDiagram
  participant T as terminal
  participant L as input loop
  participant D as Decoder
  T->>L: 0x1b
  L->>D: feed([0x1b])
  D-->>L: [] (has_pending = true)
  alt a byte comes within ESC_TIMEOUT (25 ms)
    T->>L: 'j'
    L->>D: feed(['j'])
    D-->>L: [<A-j>]
  else no byte within 25 ms
    L->>D: flush_pending()
    D-->>L: [<Esc>]
  end
```

A terminal sends all bytes of one key in one write, so 25 ms is long enough. A human cannot type
Esc and then another key within 25 ms. Options `esc_timeout_ms` changes the value (Task 1.7).

`flush_pending` also handles an incomplete sequence. For example, `ESC [` with nothing after it
gives `<Esc>` and then `[`.

### Byte sequences that the decoder understands

| Bytes | Key |
|---|---|
| a UTF-8 char | `Char(c)` |
| `0x0d` | `<CR>` |
| `0x09` | `<Tab>` |
| `0x7f` | `<BS>` |
| `0x00` | `<C-Space>` |
| `0x01`–`0x1a` | `<C-a>` … `<C-z>`. `0x08` is `<C-h>`, `0x0a` is `<C-j>`. |
| `0x1c`–`0x1f` | `<C-\>` `<C-]>` `<C-^>` `<C-_>` |
| `ESC` + key | that key with Alt: `<A-j>` |
| `ESC ESC` | `<Esc>`, then the second `ESC` is decoded again |
| `ESC [ A`/`B`/`C`/`D`/`H`/`F` | `<Up>` `<Down>` `<Right>` `<Left>` `<Home>` `<End>` |
| `ESC [ 1 ; m A` | the same keys with modifiers. `m` = 1 + bits: shift 1, alt 2, ctrl 4 |
| `ESC O A`…`D`, `H`, `F`, `P`…`S` | application-mode arrows, Home, End, F1–F4 |
| `ESC [ n ~` | 1/7 Home, 2 Insert, 3 Del, 4/8 End, 5 PageUp, 6 PageDown, 11–24 F1–F12 |
| `ESC [ Z` | `<S-Tab>` |
| `ESC [ code ; m u` | kitty keyboard protocol: `code` is the Unicode code point |
| `ESC [ I`, `ESC [ O` | focus gained, focus lost |
| `ESC [ 200 ~` … `ESC [ 201 ~` | bracketed paste: one `Paste(text)`, with `\r\n` and `\r` converted to `\n` |
| any other CSI sequence | ignored |

vibi does not yet ask the terminal to turn on the kitty keyboard protocol, but it can decode the
`CSI u` form. Phase 3 can turn it on, to tell `<Tab>` from `<C-i>`. Until then, both arrive as
`<Tab>`, and both are bound to `jump_forward`.

### Key normal form

`KeyEvent::new` puts each key in one normal form, so that equal keys compare equal:

- Shift on a char is part of the char. `A` is `Char('A')`, not `Char('a')` with Shift.
- Ctrl with a letter uses the lowercase letter. `<C-W>` is `<C-w>`.
- Shift-Tab is `BackTab`.

`input::notation` parses and prints Vim notation: `"ihello<Esc>"`, `"<C-w>v"`, `"<A-o>"`, `"<lt>"`.
An unknown name in `<…>` is an error, so a typo in a key binding fails at start-up.

## Output: the escape sequences that vibi writes

The VT parser in the tests (Task 1.12) accepts only the sequences in this table. If vibi writes a
sequence that is not here, a test fails. Add each new sequence here and in `escape.rs`.

| Constant or function | Sequence | Job |
|---|---|---|
| `ENTER_ALT_SCREEN` | `ESC [?1049h` | Use the alternate screen. |
| `LEAVE_ALT_SCREEN` | `ESC [?1049l` | Go back to the shell screen. |
| `HIDE_CURSOR` | `ESC [?25l` | Hide the cursor during a frame. |
| `SHOW_CURSOR` | `ESC [?25h` | Show the cursor. |
| `SYNC_BEGIN` | `ESC [?2026h` | Begin a synchronized update: the terminal waits for `SYNC_END`. |
| `SYNC_END` | `ESC [?2026l` | End a synchronized update. |
| `ENABLE_BRACKETED_PASTE` | `ESC [?2004h` | Mark pasted text. |
| `DISABLE_BRACKETED_PASTE` | `ESC [?2004l` | Stop marking pasted text. |
| `ENABLE_FOCUS_EVENTS` | `ESC [?1004h` | Report focus changes. |
| `DISABLE_FOCUS_EVENTS` | `ESC [?1004l` | Stop reporting focus changes. |
| `ENABLE_MOUSE` | `ESC [?1002h ESC [?1006h` | Report the left button, the wheel and drags, with SGR coordinates (`ESC [ < b ; x ; y M`, or `m` for a release). |
| `DISABLE_MOUSE` | `ESC [?1006l ESC [?1002l` | Stop reporting the mouse. |
| `ENABLE_SCHEME_EVENTS` | `ESC [?2031h` | Report color scheme changes as `ESC [ ? 997 ; n n`. A terminal without it ignores this. |
| `DISABLE_SCHEME_EVENTS` | `ESC [?2031l` | Stop reporting color scheme changes. |
| `QUERY_BACKGROUND` | `ESC ] 11 ; ? ESC \\` | Ask for the background color. |
| `ENABLE_KEY_REPORTING` | `ESC [>1u` | Kitty keyboard protocol, level 1: `Ctrl`+digit and other keys with no legacy code arrive as `ESC [ code ; mods u`. A terminal without it ignores this. |
| `DISABLE_KEY_REPORTING` | `ESC [<u` | Go back to the earlier key mode. |
| `RESET_STYLE` | `ESC [0m` | Reset colors and attributes. |
| `CLEAR_SCREEN` | `ESC [2J` | Clear the screen. |
| `move_to(x, y)` | `ESC [ y+1 ; x+1 H` | Move the cursor. |
| `cursor_shape(Block / Bar / Underline)` | `ESC [2 q`, `ESC [6 q`, `ESC [4 q` | Steady cursor shapes. |
| `DEFAULT_CURSOR_SHAPE` | `ESC [0 q` | The user's cursor shape. |
| `sgr(style)` | `ESC [ … m` | Colors and attributes (Task 1.6). |

The restore sequence (`raw::restore_terminal`) is: `RESET_STYLE`, `DISABLE_BRACKETED_PASTE`,
`DISABLE_MOUSE`, `DISABLE_FOCUS_EVENTS`, `DISABLE_SCHEME_EVENTS`, `DEFAULT_CURSOR_SHAPE`, `SHOW_CURSOR`, `SYNC_END`, `LEAVE_ALT_SCREEN`.

## Mouse

`Options::mouse` (default on) makes the backend send `ENABLE_MOUSE`. The decoder turns each SGR
report into `Event::Mouse` (`input::mouse::MouseEvent::from_sgr`). Coordinates start at 1 on the
wire and at 0 in vibi. Other buttons, and events with Shift, Alt or Ctrl, are dropped. With
reporting on, the terminal keeps its own text selection for Shift+drag.

`app::mouse` handles the events. It ignores them while a popup, the command line or a confirm
prompt is open.

| Event | Action |
|---|---|
| Down on text | Focus the window. One cursor at the cell. Ends a visual mode. |
| Down on a gutter or status line | Focus the window only. |
| Drag | Visual mode from the Down cell to the cell under the pointer. After the end of a line, the selection takes [the line break](vi-grammar.md#the-line-break). Not in insert mode. |
| Wheel | Scroll the window under the pointer by 3 lines. The focus stays. |

`mouse::text_pos` maps a cell to a char index: it adds `top_line` and `left_col`, and with `wrap`
it walks the wrapped rows as `ui::editor_view` does. A cell past a line end gives the line end,
and a cell below the text gives the last line.

`:set mouse` and `:set nomouse` send the sequence at once (`App::handle_event`).

## Theme follows the terminal

The theme shades (cursor line, status line, popups) start from the terminal background, which
`term::probe` reads once at start-up. When the user switches between dark and light, the terminal
changes its colors, but the shades stay. To fix this, vibi sends `QUERY_BACKGROUND` on each
`FocusGained` event and on each `ESC [ ? 997 ; n n` report. The decoder turns the OSC 11 reply into
`Event::Background`, and `App::on_background` builds the theme again with `config::themes::resolve`.
`VIBI_BACKGROUND` disables the query.

## Debugging: `vibi --keytest`

Run `vibi --keytest` and press keys. Each decoded event is shown in Vim notation and in debug form.
Press `q` to quit. Use it to see what a terminal sends for Alt, the arrow keys and paste. In
macOS Terminal, set "Use Option as Meta key" for Alt keys. Ghostty, kitty, WezTerm and iTerm2 have
equivalent settings.

```
<A-o>        KeyEvent { code: Char('o'), mods: Mods(2) }
<Del>        KeyEvent { code: Delete, mods: Mods(0) }
Paste("pa\nste")
```
