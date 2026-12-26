# Widen, narrow and the `<Space>` leader

## Widen and narrow

Code: `src/core/widen.rs` (the ladder), `src/commands/widen.rs` (the commands),
`View::widen` in `src/editor/view.rs` (the stacks).

| Key | Mode | Action |
|---|---|---|
| `<C-9>`, `<A-o>` | normal, visual | Select the next larger text object at each cursor. Enter charwise visual mode, or linewise visual mode for lines up to the end of the text. |
| `<C-0>`, `<A-i>` | visual | Go back to the range before the last `<C-9>`. Below the first step, leave visual mode. |

### The ladder

`TextObjectLadder::expand(text, range)` collects these objects at the start of the range, inner and
around: word, the three quotes, the four bracket pairs and tags at each nesting depth, paragraph,
and the whole file. It picks the smallest one that **strictly contains** the range. An object
that is equal to the range is skipped, so `i(` is skipped when `a"` already covers the same text, and
`aw` is skipped on the only word of a line (it does not take the indent).

```
f("a|bc d")      start: the empty range at the cursor
    abc          iw
    abc␠         aw
    abc d        i"
   "abc d"       a"
  ("abc d")      a(
f("abc d")       ip, then the whole file
```

A multi-line block uses the linewise inner range, as `i{` does: `{\n    ab\n}` gives `    ab\n`
first, then the whole block.

A charwise selection cannot take the last line break of the text (see
[vi-grammar.md](vi-grammar.md#the-line-break)). Thus the whole file, or its last paragraph, is a
linewise selection (`VisualKind::of_range`).

`SelectionLadder` is a trait. A buffer with a syntax tree uses `syntax::objects::SyntaxLadder`
instead: the next larger node of the tree ([syntax.md](syntax.md)). The ladder follows the
filetype: `:filetype yaml` gives the buffer the YAML tree and clears the stacks of its views.

### The stacks

The plan put a `widen_stack` in each `Cursor`. `Cursor` is `Copy`, and many commands copy it, so
the stacks are in the view instead: `View::widen` holds one stack per cursor and the history
revision of the document.

- `<C-9>` finds the stack whose top is the cursor's selection, or starts one, and pushes the next
  range.
- `<C-0>` finds the same stack and pops it.
- A cursor that moved does not match its stack any more. An edit changes the revision, and the next
  `<C-9>` or `<C-0>` drops all stacks.

## The `<Space>` leader

Code: `src/commands/leader.rs`, `bind_leader` in `src/input/default_keys.rs`.

`<Space>` is a group in normal and visual mode. In operator-pending mode it is still the motion
`l`, so `d<Space>` works.

| Keys | Action |
|---|---|
| `<Space>w…` | The `<C-w>` window commands: `<Space>wv` splits. |
| `<Space>y` | Yank the line (normal) or the selection (visual) to the clipboard, register `+`. |
| `<Space>p` | Paste from the clipboard after the cursor, or over the selection. |
| `<Space>/`, `<Space>g` | Live grep: search the project root in a picker (`:grep`). |
| `<Space>f b s d` | Pickers: files, buffers, symbols, diagnostics. Phase 3. Now they show "not yet". |
| `<Space>r a k` | Rename, code action, hover. Milestone 2D binds them. |

### The project root

Code: `src/editor/root.rs` (the rules), `Document::root`, `Editor::project_root`,
`Editor::root_of` and `Editor::add_doc` in `src/editor/mod.rs`, `handle_picker_request` in
`src/app/pickers.rs`.

Each document has a **project root**. The file picker (`<Space>f`, `:find-file`), the live grep
(`<Space>/`, `<Space>g`, `:grep`) and the workspace symbol scan search the root of the focused
document, not the working directory. `git ls-files` and `rg` run in the root, so the list shows
paths relative to the root. The root is also the default root of the language server of the
document (see [lsp.md](lsp.md#4-the-registry-and-the-handshake)).

`Editor::open_path` and `Editor::load_doc` find the root once, when they read the file, and store
it in `Document::root`. Every open goes through them: the file arguments, `:e`, `gd`, a picker.
`project_root` walks up from the directory of the file and stops at the first directory that
matches one of these rules:

1. The directory holds `.git`. A `.git` directory and a `.git` file (a worktree) both match.
2. The parent of the directory has the name `.config`. `~/.config/nvim/after/ftplugin/c.vim`
   gives `~/.config/nvim`.

The nearest match wins. If no directory matches, the root is the working directory at the time
of the open. The walk removes `.` and `..` lexically and does not resolve symlinks. A relative
file name starts from the working directory.

The root is not the working directory, and an open never changes the working directory. With
the working directory `app/config` of a Rails app and the file `app/config/routes.rb`, the root
is `app` (it holds `.git`), and `:pwd` still prints `app/config`.

After the open, the root of a document does not change. `:e!` keeps it. `:cd {dir}` changes the
working directory only, as in Vim. A document with no path (the start screen, `:enew`, a help
page) has no stored root: `Editor::root_of` walks up from the working directory at each use, so
after `:cd` it follows the new directory. A buffer that gets its path from `:w {file}` stores the
root of that file.

A picker reads `Editor::project_root` once, when it opens. The live grep keeps that root while it
is open.
