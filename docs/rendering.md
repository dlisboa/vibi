# Rendering

vibi draws the screen in two stages. The UI draws the full frame into a `Surface` in memory. Then a
`Backend` sends only the cells that changed since the last frame.

```mermaid
flowchart LR
  editor["Editor<br/>(read only)"] --> render["ui::render<br/>(Task 1.7)"]
  render --> next["Surface: next frame"]
  prev["Surface: previous frame"] --> diff
  next --> diff["Surface::diff"]
  diff --> backend["Backend::draw"]
  backend -->|"TerminalBackend"| bytes["one write:<br/>SYNC_BEGIN … SYNC_END"]
  backend -->|"TestBackend"| mem["frame kept in memory<br/>(harness, snapshots, SVG)"]
```

Code: `src/core/rect.rs`, `src/ui/cursor.rs`, `src/ui/style.rs`, `src/ui/surface.rs`, `src/term/backend.rs`,
`src/term/escape.rs` (`sgr`) and `src/testing/svg.rs`.

## The surface

A `Surface` is a grid of `Cell`s that covers a `Rect` of the screen. Coordinates are screen
coordinates, counted from the top-left corner. A `Cell` holds a symbol and a `Style`.

### Wide chars

A wide char (CJK, most emoji) uses two cells. Its own cell holds the char. The cell after it is a
**continuation cell**, with an empty symbol:

```
x:      0     1     2     3
      ┌─────┬─────┬─────┬─────┐
      │  a  │ 日  │ ""  │  b  │
      └─────┴─────┴─────┴─────┘
```

`Surface::set_str` keeps three rules:

1. It never writes half of a wide char. If a wide char does not fit before `max_x`, it writes a
   blank instead.
2. If a write covers one half of a wide char, the other half becomes a blank. Otherwise a stale
   continuation cell stays on the screen.
3. A zero-width char, for example a combining accent, joins the cell before it. Phase 3 replaces
   this with full grapheme clusters.

The caller expands tabs and shows control chars as `^X` before it calls `set_str`.

### Smart soft wrap

Code: `src/core/wrap.rs`, `src/ui/editor_view.rs`, `src/core/motion/line.rs`, `src/app/mouse.rs`,
`src/editor/view.rs`.

Column-based soft wrap splits a line at the right window edge, even in the middle of a word, and
starts every continuation row at column 0. Smart soft wrap changes only how long lines display; it
never modifies the buffer text:

```text
Column wrap:                           Smart soft wrap:
  1     if let Some(config) = load_co    1     if let Some(config) =
    nfig(path) && config.is_valid() {          ↪ load_config(path) &&
  2         start(config);                     ↪ config.is_valid() {
                                         2         start(config);
```

- **Word boundaries (`linebreak`):** `src/core/wrap.rs:wrap_line` breaks after the last whitespace
  that fits on the row. If a single word is wider than the row, it falls back to a grapheme split.
  Leading indentation on row 0 is never a break point, so an indented over-long word does not leave
  a blank first row.
- **Hanging indent (`breakindent`):** continuation rows repeat the line's leading indentation in
  display columns. On narrow windows or deeply indented lines, the prefix is capped so text keeps
  at least `min(20, ceil(body_width / 2))` columns (minimum 2 when the window permits).
- **Wrap indicator (`wrap_indicator`):** continuation rows draw the indicator string (default `↪ `)
  after the hanging indent in `Theme::wrap_indicator`.
- **Single source of truth:** `src/core/wrap.rs:wrap_line`, `src/core/wrap.rs:cursor_in_rows`, and
  `src/core/wrap.rs:char_col_at_row_x` drive `src/ui/editor_view.rs:render_wrapped`,
  `src/core/motion/line.rs:vertical_screen` (`gj`/`gk`), `src/app/mouse.rs:text_pos`, and
  `src/editor/view.rs:scroll_to_cursor_opts`.
- **Decorations:** each wrapped row renders through a `RowWindow` with `(col_start, col_end,
  prefix_cols)`. Syntax spans, visual selections, search matches, bracket matches, diagnostic
  undercurls, and secondary cursors clip to `[col_start, col_end)` and shift right by
  `prefix_cols`. Indent guides continue down the hanging indent, and inline diagnostics and `⏎`
  markers draw on the last subrow only.

### Styles in layers

Each part of a `Style` is optional. `None` means "keep the value below". The UI draws in layers,
for example the text, then the cursor line background, then the selection. `Style::patch` puts one
layer on another. `Surface::set_style` patches a style onto a rect and keeps the text.

## The diff

`Surface::diff(&prev)` returns the cells that differ from the previous frame, in row order. If the
two surfaces have different areas (after a resize), it returns all cells. It skips continuation
cells, because the wide char before them covers them.

Example: the cursor moves from line 1 to line 2. Only the status line position changes:

```
prev:  │ NOR  main.rs        1:1 │        next:  │ NOR  main.rs        2:1 │
diff:  one cell, the "1" before ":1"
```

## The bytes for one frame

`TerminalBackend::draw` builds one `String` and writes it with one `write_all`:

1. `SYNC_BEGIN` (`ESC [?2026h`): the terminal holds the screen until `SYNC_END`. The user never
   sees half a frame.
2. `HIDE_CURSOR`.
3. After a resize: `RESET_STYLE` and `CLEAR_SCREEN`.
4. For each changed cell: a `move_to` only if the terminal cursor is not already there, an `sgr`
   only if the style is not already active, then the symbol. After a cell, the terminal cursor is
   at `x + width`, so a run of changed cells needs one `move_to`.
5. `RESET_STYLE`, if any style was set.
6. The cursor: `move_to`, the cursor shape, `SHOW_CURSOR`. With no cursor position, the cursor
   stays hidden.
7. `SYNC_END` (`ESC [?2026l`).

Example: the cells `ab` in red at column 2, row 1, and the cursor (bar) at column 3, row 1:

```
ESC[?2026h ESC[?25l ESC[2;3H ESC[0;38;5;1m ab ESC[0m ESC[2;4H ESC[6 q ESC[?25h ESC[?2026l
```

`escape::sgr` always starts with `0` (reset), then adds the attributes and colors. The output then
does not depend on the style that was active before.

## The test backend and pictures

`TestBackend` keeps the last frame and the cursor state in memory. The headless harness (Task
1.8) draws through it, so tests can read the screen as text (`Surface::to_text`) and compare it
with a snapshot.

`testing::svg::surface_to_svg` turns a surface into an SVG picture. Each cell is 8.4 × 18 pixels.
A run of cells with the same background becomes one `<rect>`. A run of text with the same style
becomes one `<text>`. A wide char gets its own `<text>`, because its glyph in the font is not always
exactly two cells wide. `cargo xtask shot` (Task 1.12) converts the SVG to PNG.

## The compositor

Code: `src/ui/compositor.rs`, `src/ui/popup.rs`, `src/ui/which_key.rs`.

The editor view is the base of each frame. `App::layers` (a `Compositor`) is a stack of `Component`s
over it: popups now, menus and pickers later.

```
layer 1   ┌ which-key ┐     drawn last
base      editor view       ui::render
```

- `App::render` draws the base with `ui::render`, then `Compositor::render` draws each layer, bottom
  first.
- A key goes to the layers first, top first (`Compositor::handle_key`). A layer returns `Consumed`
  (it keeps the key), `Ignored` (the key goes down) or `Close { pass_on }` (the layer closes, and the
  key goes on if `pass_on`). Only a key that no layer keeps reaches the modes.
- A layer can have background work. `App` calls `Component::poll(now)` after each event and from
  `tick`, and adds `Component::deadline` to `next_deadline`. The picker uses this to take the
  items of its job and to start a debounced search (`src/ui/picker_source.rs`).

### The picker

Code: `src/ui/picker.rs`, `src/ui/picker_matches.rs`, `src/ui/picker_source.rs`,
`src/app/pickers.rs`, `src/app/file_list.rs`, `src/job.rs`.

- **Rows.** `Matches` keeps the indices of all matching items, and the best `MAX_ROWS` (200) rows
  with their scores and matched chars. Only these rows are drawn. A narrower query scores again all
  matching indices, so a match outside the 200 rows is not lost. A new batch is scored alone and
  merged into the rows; the selected item stays selected.
- **Listing.** `Picker::with_job` (the file picker) takes the job that lists the files. The query
  filters the loaded items. `<C-c>` cancels the job; the loaded items stay, and a change of the query
  does not list again.
- **Live search.** `Picker::live` (grep) starts a job per query. A change of the query cancels the
  job at once and starts the next one `DEBOUNCE` (150 ms) after the last change. The first query of
  `:grep text` starts at once. `<C-c>` cancels the job and the waiting search; the next change of the
  query starts a new one.
- The prompt shows `matches/items`, with a `+` while the job runs.
- **Preview.** The line of the item has the background `Theme::popup_cursorline`, and its number the
  style of the current line number. The cursor line of the editor is too close to the color of a
  popup to show here, so the theme has its own shade (`from_palette`, `shade(0.17)`).
- **Muted location.** `PickerItem::muted_len` is the number of chars at the start of a row that are
  `path:line:col`. The list draws them in the color of a comment, and dims them (`DIM`) on the
  selected row, where the comment color has little contrast. The text after them stays normal. The
  file picker returns 0: its path is the text. `app::pickers::Entry` gives a length for the rows
  that open a location (grep, diagnostics, `gr`, `gd`).

The `:sh` output popup (`src/ui/shell_output.rs`) is a layer too; see [ex.md](ex.md#sh-cmd-the-output-popup).

`popup::place` finds a rect near an anchor (the bottom right, above the command line, the cursor,
or the center) and clamps it into the screen above the status line. `popup::draw_box` draws the
background, a rounded border (`╭╮╰╯─│`) and an optional title.

## Menus and command-line completion

Code: `src/ui/menu.rs`, `src/ui/cmdline.rs`.

`Menu<T: MenuItem>` draws a scrollable list in a rounded popup with 1 cell of horizontal padding.
When the items overflow the height, a `▐` scrollbar appears on the right inner column. When the
selected item returns `doc() == Some(_)`, a rounded side panel opens beside the menu with
word-wrapped text.

- Command-line `<Tab>` completion opens a `Menu` above the status line (`Anchor::AboveCmdline`).
  Ex commands and `:set` options show their description in the side panel.
- LSP code actions and completion wrap `Menu` in `ActionMenu`.

## Error box

Code: `src/ui/error_box.rs`, `src/ui/cmdline.rs`.

A message of level `Level::Error` (`Editor::set_error`) is drawn as a box above the command line, in
the place of the completion grid (`Anchor::AboveCmdline`). The last row stays empty.

```text
╭─ Error ───────────────────────────────────────╮
│ Language server: /Users/me/.local/share/mise/ │
│ installs/ruby/3.3.10/lib/ruby_lsp/document.rb │
╰───────────────────────────────────────────────╯
```

- The border and the title are red (`message_error`). The text has the popup colors, because many
  lines of red text are hard to read.
- Each line wraps at the width of the box. The box has at most 12 text rows, and fewer on a short
  screen; then the last row is `…`.
- A warning (`Editor::set_warning`, for example "search hit BOTTOM") and an information message stay
  on the message line. Only errors get the box.
- The next key closes the box, as it does for any message.

## Which-key

When a key leaves `Pending` waiting, the app stores the time (`pending_since`). If no key arrives
within `Options::which_key_delay_ms` (300 ms), `App::tick` opens a `WhichKey` layer.
`Pending::waiting` tells what the keys wait for:

| Waiting for | The popup lists |
|---|---|
| the next key of a group (`g`, `z`, `<C-w>`, `i`, `a` …) | each child key with the doc of its action, or `+label` for a group |
| a motion, after an operator | the operator-pending map: motions, text objects |
| a motion, after the surround operator `s` | only the groups `a` (around) and `i` (inner) (`Waiting::Objects`); the other motions work but are not listed |
| a register, after `"` | the registers that hold text, with a preview |
| a mark, after `'` or `` ` `` | the marks, with their line |

The group labels come from `Keymap::label` (for example `g` is "goto"). The popup closes on the next
key, and the key then runs as usual.

### The timer

`App::run` waits for the next event or for `App::next_deadline`, whichever comes first
(`Receiver::recv_timeout`); a timeout runs `App::tick`. Timers read the time from `App::clock`. In
tests it is a fake clock (`Clock::Fake`), and `Harness::tick(ms)` moves it, so timer tests need no
sleep:

```rust
h.keys("g");
h.tick(300);
assert!(h.screen().contains("goto"));
```
