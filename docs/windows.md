# Windows

Code: `src/editor/layout.rs`, `src/commands/windows.rs`, `src/commands/ex/windows.rs`.

A window is a `View`: a document, cursors and a scroll position. Several views can show the same
document. `Editor::layout` places the views on the screen.

## The layout tree

```
:sp then :vsp                    Editor::layout
┌──────────┬──────────┐          Split(Horizontal)
│ view 3   │ view 2   │          ├─ Split(Vertical)  weight 1
├──────────┴──────────┤          │  ├─ Leaf(3)      weight 1
│ view 1              │          │  └─ Leaf(2)      weight 1
└─────────────────────┘          └─ Leaf(1)          weight 1
```

- `Horizontal` stacks its children (`:sp`). `Vertical` puts them side by side (`:vsp`), with a
  one-column separator (`│`) between two children.
- Each child has a weight. `Layout::areas` shares the space by weight: each child gets its share
  rounded down, and the last child gets the rest. A window keeps at least `MIN_H` rows (one text row
  and its status line) and `MIN_W` columns, as long as the screen has room.
- `split` puts the new window **after** the target (below or on the right). This is the opposite of the Vim default. If the
  target's parent already splits in the same direction, the new window joins that parent and takes
  half of the target's weight. Else the target becomes a new split of the two windows.
- `remove` takes a window out. A split that has one child left becomes that child.

`Editor::prepare_frame` computes the areas before each frame. Each view's area includes its status
line, so each window has its own status line. Only the focused window shows the mode and uses the
active status line colors. The text of a window without the focus is not dimmed.

## Commands

| Keys | Ex | Action |
|---|---|---|
| `<C-w>s` | `:sp [file]`, `:split`, `:horizontal-split` | split, the new window below |
| `<C-w>v` | `:vs [file]`, `:vsplit`, `:vertical-split` | split, the new window on the right |
| `<C-w>n` | `:new`, `:vnew` | a new window with an empty buffer |
| `<C-w>q` `<C-w>c` | `:q`, `:close`, `:window-close` | close the window; `:q` on the last window quits |
| `<C-w>o` | `:only`, `:window-only` | close all other windows |
| `<C-w>w` `<C-w>W` | | the next or previous window, in layout order |
| `<C-w>p` | | the window that had the focus before |
| `<C-w>x` | | exchange this window with the one that had the focus before; the cursor stays at the same place on the screen |
| `<C-w>h j k l` | | the window on that side |
| `<C-w>H J K L` | | move the window to that edge of the screen |
| `<C-w>=` | | all weights to 1 |
| `N<C-w>+` `N<C-w>-` | | N rows taller or shorter |
| `N<C-w>>` `N<C-w><` | | N columns wider or narrower |
| `<C-w>_` `<C-w>\|` | | as tall or as wide as possible |

Each `<C-w>` key also works with Ctrl on the second key (`<C-w><C-j>`), as in Vim.

### Finding a neighbor

`Layout::neighbor` uses geometry, not the tree. The candidates are the windows whose edge touches the
current window on that side and that overlap it. Among them, the window that covers the cursor's
screen row (for `h` and `l`) or column (for `j` and `k`) wins. Thus `<C-w>k` from a wide bottom
window goes to the top window above the cursor.

`View::scroll_to_cursor` scrolls by buffer lines. With `:set wrap`, a line can use several rows,
so `View::scroll_wrapped` then scrolls down until the row of the cursor is in the window, with
`scrolloff` rows below it.

`View::cursor_cell` gives the screen cell of the cursor. It counts the rows of the wrapped lines
(`:set wrap`) and the cells of the inlay hints. `ui::editor_view` draws the terminal cursor at the
same cell. Several keys can arrive before a frame, so the command first calls
`Editor::scroll_focused`, which gives each view its area in the present layout.

### Resizing

`Layout::resize` finds the nearest split in the direction of the change that holds the window. It
gives the window its new size (at least the minimum, at most what the other children leave), and the
other children share the rest in proportion to their old sizes. The weights then hold sizes in cells
until the next `<C-w>=`.

## Several views of one document

The focused view maps its own cursors when it changes the text (`Document::apply`). The other views
of the same document must map theirs too. Each document logs its changes in
`Document::change_log`, also those of undo and redo (`Document::undo`, `Document::redo`, which also
map the marks). After each event, `Editor::sync_views` maps the cursors of every other view through
the log and clears it. Such a cursor stays on its line and at its text, as a mark does
(`Change::map_mark`).

## Buffers stay loaded

`:e file`, `:sp file` and `:vs file` show the file in a window. A document that is already open for
that path is used again; else the file is read into a new document. The old document stays loaded,
also when it has unsaved changes: as in Neovim, `hidden` is always on. `:q` on the last window and
`:qa` refuse while any buffer has unsaved changes (`E37`), unless `!`. `:e` without a file reloads the
current file and refuses to drop unsaved changes, unless `:e!`.

## Several files at start

Code: `src/editor/arglist.rs`, `src/main.rs`.

`vibi a b c` and `:args a b c` call `Editor::open_args`. It sets `Editor::arglist` and opens the files
in list order, so the buffer numbers follow the list. The first file that opens shows in the focused
window (`open_path`); the others are loaded with `load_doc`. A file that does not exist opens as a
new buffer. An error does not stop the other files; `open_args` returns the first error.

With `-O` (`Dir::Vertical`) or `-o` (`Dir::Horizontal`), each file after the first gets a window from
`Editor::split`. `split` puts the new window after the focused one and gives it the focus, so the
next split goes after it: the windows are in list order, left to right or top to bottom. The splits
join one parent, but each new window takes half of the last weight. `Layout::equalize` then sets all
weights to 1, and the focus goes back to the first window.

`:args` without files shows `Editor::arglist`, with the file of the current buffer in brackets:
`a.rs [b.rs] c.rs`.

## Buffer commands

Code: `src/commands/ex/buffers.rs`. Buffer numbers are `DocId`s, counted 1, 2, 3 … in the order the
buffers were opened (documents have their own counter, separate from views).

| Command | Aliases | Action |
|---|---|---|
| `:ls` | `:buffers`, `:buffer-list` | the buffer list (see below) |
| `:b N`, `:b text` | | show buffer N, or the only buffer whose path contains `text` |
| `:bn`, `:bp` | `:buffer-next`, `:buffer-previous` | the next or previous buffer, with wrap-around |
| `:bd[!] [N]` | `:buffer-close` | delete a buffer; refuse with unsaved changes unless `!` (`E89`) |
| `:e#`, `<C-^>` | `:balt` | the alternate buffer: the one the window showed before |
| `:wa` | `:write-all` | write all modified buffers that have a file |
| `:wqa`, `:xa` | `:write-quit-all` | write all, then quit |
| `:cd [dir]`, `:pwd` | | change or show the working directory |
| `:filepath` | `:path` | show the absolute path of the file of the buffer; `E32` for a buffer with no file |
| `:args [file ...]` | | open the files as buffers and show the first; alone, show the argument list |

`:ls` shows one line per buffer: `  2 %a + "name" line 3`. `%` is the current buffer, `#` the
alternate, `a` a buffer that a window shows, `h` a hidden buffer, `+` unsaved changes. A message of
several lines covers the rows above the command line; the next key closes it (`:` also opens the
command line).

When `:bd` deletes a buffer, each window that shows it shows the alternate buffer, another buffer, or
a new empty buffer.
