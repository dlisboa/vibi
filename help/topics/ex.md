# Ex commands

Press |:| to type an ex command, then `<CR>`. `<Esc>` cancels.

    :[range]name[!] [arguments]

- A name matches in full, or as any prefix from its short form: `:bd`,
  `:bde`, `:bdelete`. Many commands also have a readable alias:
  `:buffer-close`.
- `!` changes the command: `:q!` drops changes.
- [range] gives the lines (|ranges|). A range alone goes there: `:42`.
- `<Up>` and `<Down>` go through the history.
- `<Tab>` completes command names, files, buffers, options and help
  tags, and shows the matches in a grid above the line: `:l<Tab>`
  lists every command that starts with `l`. The grid has one column
  after the other, from the top down. `<Tab>` and `<S-Tab>` go to the
  next and the previous match. `<Right>` and `<Left>` go to the next
  and the previous column; `<Up>` and `<Down>` to the previous and the
  next match. The last row has the documentation of the match. Any
  other key closes the grid.

## Files and quitting

|:write| |:wq| |:xit| |:quit| |:qall| |:wall| |:wqall| |:edit| |:read|
|:recover|

## Lines

|:delete| |:yank| |:move| |:copy| |:join| |:>| |:<| |:reflow| |:normal|

## Search and replace

|:substitute| |:&| |:global| |:vglobal| |:nohlsearch|

## Buffers and windows

|:ls| |:buffer| |:bnext| |:bprevious| |:bdelete| |:balt|
|:split| |:vsplit| |:new| |:vnew| |:close| |:only|

## Other

|:!| |:sh| |:suspend| |:cd| |:pwd| |:filepath| |:set| |:filetype| |:help|
|:format|
|:lsp-log| |:lsp-restart| |:lsp-stop|
