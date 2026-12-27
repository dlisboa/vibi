# The language server client

vibi talks to language servers with its own JSON code and std threads. There is no `serde` and no
async runtime (spec §4).

## 1. JSON

Code: `src/lsp/json.rs`.

`Json` is a plain enum. Two choices differ from a general JSON library:

- `Json::Obj` is a `Vec<(String, Json)>`, not a map. It keeps the input order, so a printed message
  is equal to the message a test wrote. LSP objects are small, so a linear `get` is fast enough.
- An integer that fits in an `i64` is `Json::Int`. Request ids, line numbers and versions stay exact.
  Other numbers are `Json::Num(f64)`.

The parser is a recursive descent over bytes. It rejects input nested deeper than `MAX_DEPTH`
(128), so a bad server cannot overflow the stack. `\uXXXX` escapes decode surrogate pairs; a lone
surrogate becomes U+FFFD.

Build messages with `obj!`; each value goes through `Json::from`:

```rust
let msg = obj! { "jsonrpc" => "2.0", "id" => 1, "method" => "shutdown" };
```

## 2. Transport

Code: `src/lsp/transport.rs`.

```text
Content-Length: 52\r\n
\r\n
{"jsonrpc":"2.0","id":1,"method":"initialize",...}
```

`write_message` prints the body, then writes the header and the body in one write and flushes.
`read_message` reads header lines up to the empty line, uses only `Content-Length`, then reads
exactly that many bytes with `read_exact`. A pipe can return a message in many small reads; the
`BufRead` hides that. A body larger than 64 MiB is an error.

## 3. Threads and the client

Code: `src/lsp/client.rs`.

```text
             Registry / Client::send ──mpsc──▶ writer thread ──stdin──▶ server
App::run ◀──Event::Lsp(id, Message)── reader thread ◀──stdout── server
                                                   server stderr ──▶ ~/Library/Logs/vibi/lsp-<lang>.log
```

Each server has a writer thread and a reader thread. They hold no editor state. The main thread
sends a message by a channel send, so a slow server never blocks a key. At the end of the stream
the reader sends `LspEvent::Exited`; the app shows "The rust language server exited" and goes on.

A `Spawner` starts a server and returns its streams (`Connection`). The app uses
`process_spawner`, which looks up the program on `PATH` and runs it in the server root. Tests
use `testing::fake_lsp::FakeLsp`, a server in a thread of the test process that talks over two
`std::io::pipe`s. So the tests need no server program, and they run the real client code.

## 4. The registry and the handshake

Code: `src/lsp/registry.rs`, `src/config/lsp.rs`.

`Registry::ensure_for(language, path, project_root)` returns the server for a file. The app
gives the language of the document (`Document::language`, see
[syntax.md](syntax.md#languages)) and its project root (`Document::root`, see
[widen.md](widen.md#the-project-root)). `didOpen` sends the same language as the `languageId`.

1. Take the `ServerSpec`s of the language, in order (`cfg.lsp.servers`).
2. Find the root with `server_root`:
   - Usually the root is the project root. Thus all files of one project share one server, and
     the server gets the project root as `rootUri`. For a Rust workspace, the server root is the
     workspace, not the crate of the file.
   - A monorepo is the exception. If the spec has root markers and none of them is directly in
     the project root, the root is the nearest directory above the file with a marker of the
     spec, else the directory of the file. `.git` does not count for this test. For example,
     `mono/.git` and `mono/tool/Cargo.toml` give the root `mono/tool` to `mono/tool/src/main.rs`.
   - A file outside its project root (the root came from the working directory) also uses the
     nearest marker.
3. If a live server for `(spec, root)` exists, use it. Else start one. If it does not start (the
   program is not on `PATH`), remember the failure and try the next spec.

`LspConfig::defaults` has the default specs. For Ruby there are two: `ruby-lsp`, then
`solargraph stdio`. Both use the root markers `Gemfile`, `.ruby-version`, `Rakefile` and `.git`.
`language_for` gives the `ruby` language to `.rb`, `.rake`, `.gemspec` and `.ru` files, to
`Gemfile`, `Rakefile`, `Guardfile`, `Capfile` (and other Ruby DSL files), and to files with a
`ruby` shebang.

ruby-lsp has two requirements in the project root:

- If the root has a `Gemfile`, it must also have a `Gemfile.lock`. Without the lock file,
  ruby-lsp writes "Run `bundle install`" to its log (`:lsp-log`) and exits.
- ruby-lsp writes a composed bundle to `.ruby-lsp/` in the root and runs `bundle install` for
  it. If that fails, it continues without the composed bundle.

```mermaid
sequenceDiagram
  participant A as App
  participant R as Registry
  participant S as server
  A->>R: ensure_for("rust", main.rs)
  R->>S: initialize (positionEncodings: utf-32, utf-16)
  Note over R: not ready: messages wait in the queue
  S-->>R: result.capabilities (positionEncoding)
  R->>S: initialized
  R->>S: the queued messages
  R-->>A: Incoming::Initialized
  A->>S: didOpen (next sync)
```

The registry answers requests from the server itself: `workspace/configuration` gets `null` for
each item, and other requests (`client/registerCapability`, `window/workDoneProgress/create`) get
`null`.

### The spinner

The status line shows that a server is busy, and not what it does. A server sends `$/progress`
messages with titles and counts (`12/90 crates`), and they change many times each second, so no
one can read them. `Editor::lsp_activity` (`LspActivity`) holds what the spinner needs:

- `tokens`: the work that has begun and not ended. `on_progress` adds `<server>:<token>` at `begin`
  and removes it at `end`. `report` changes nothing. When a server exits, its tokens go, because
  it will never send `end`.
- `starting`: true while a server has not answered `initialize` (`Registry::any_starting`).
  `sync_lsp` sets it after each event.
- `frame`: the frame of the spinner. `App::tick` moves it on every `SPINNER_MS` (80 ms) while
  `is_busy()`. The event loop wakes at that time (`App::next_deadline`), so the spinner turns even
  when nothing else happens.

The segment `LspStatus` shows the frame while the servers are busy. When they are not, it shows
`LSP` for a buffer that has a server, and nothing for the other buffers.

## 5. Document sync

Code: `src/app/lsp.rs`, `src/editor/lsp_state.rs`, `src/lsp/protocol.rs`.

A document that a server has open has `Document::lsp: Some(DocLsp)`. While it is `Some`,
`Document::apply` records each changeset with the text before it (a rope clone is O(1)). Undo,
redo and reload record `LspChange::Full`, because their changesets have no old text.

After each event, `App::sync_lsp` compares each document with its server:

| Document state | Sent |
|---|---|
| a path and a language, no server yet | start the server |
| server ready, not opened (`version == 0`) | `didOpen`, version 1 |
| changes recorded | one `didChange`, version + 1 |
| saved | `didSave` |
| the document is gone | `didClose` |
| the language changed (`:filetype`, `:e`, the first save) | `didClose` (if open), then `didOpen` with the new `languageId` |

The changes wait in the document until the server is ready, so every position uses the encoding
that the server chose.

A server gets the `languageId` only in `didOpen`. Three paths change the language of a buffer:
`:filetype` and `:set ft`, `:e` when the detected language is not the one before (for example, it
removes an override), and a save that gives a buffer with no path its first path. Each calls
`Editor::language_changed`, which pushes `LspAction::Reattach` if the buffer has a path. Then
`App::reattach` detaches the current buffer: `didClose` if a server has it open, remove it from
`LspState::open` and `LspState::no_server`, set `Document::lsp` to `None` and clear its
diagnostics and inlay hints. The next sync attaches it to the server of the new language and sends `didOpen`. One
server can have both languages (`javascript` and `typescript`); then it gets `didClose` and
`didOpen` for the same URI. The old server continues for its other documents. If no server has the
new language, the buffer has no server.

A change of language counts as a new request for a server. So after `:lsp-stop`, a change of
language starts a server again if the new language has one.

### Incremental changes

`changeset_to_lsp_edits(cs, old, enc)` turns one changeset into content changes. A server applies
the changes of one `didChange` in order, each to the result of the one before. The function emits
the edits of a changeset from the end of the text to the start. Then the positions of each edit
are still positions in `old`, and no position needs a second conversion:

```text
old:   foo↵bar foo↵        changeset: [0,3) → quux, [8,11) → quux
sent:  1:4–1:7 "quux", then 0:0–0:3 "quux"
```

A `didChange` with several changesets (several commands between two events) sends their edits in
order; each changeset has its own old text.

### Positions

`lsp::position` converts char indices to `(line, character)`. With `utf-32`, `character` is the char
offset in the line. With `utf-16` (the LSP default), a char above U+FFFF counts 2. A position in the
middle of a surrogate pair rounds down, and a position past the end of a line is clamped.

## 6. Diagnostics

`textDocument/publishDiagnostics` replaces `Document::diagnostics`. Only the server that has the
document open (`LspState::open`) can replace them. After a reattach to another server, a late
message of the old server (often an empty list after `didClose`) is ignored. Each `Diagnostic` has a char
range, and `Document::apply` maps it through each edit, so the signs stay on their text until the
server sends new ones. The plan put the diagnostics in a map in `Editor`; they are in `Document`
because the document maps them in the same place as its marks.

- The gutter has one more column (the sign column) while a document has diagnostics, and also from
  the start in a document whose language has a configured server (`Document::sign_column`,
  `LspConfig::handles`, set in `Editor::prepare_frame`). So the text does not move when the server
  starts or when the first diagnostic arrives. A file without a configured server gets the column
  only with a diagnostic.
- The gutter gets one more column while a document has diagnostics. It shows `●` on each line where
  a diagnostic starts, in the color of the most severe one.
- `]d` and `[d` go to the next and previous diagnostic, with wrap-around, and clear the message.
- In normal mode with no message, the message line shows the diagnostic under the cursor.

## 7. Commands

| Command | Action |
|---|---|
| `vibi --health` | Each server: found on `PATH` or not, its languages, and its root for the current directory (the `server_root` rule, with the project root of the current directory). |
| `:lsp-log` | Open the log of the server of this buffer (its stderr). |
| `:lsp-stop` | Stop the server (`shutdown`, `exit`). It stays stopped for its buffers. |
| `:lsp-start` | Start the server of this buffer, if none runs. Clears the earlier failures first. |
| `:lsp-restart` | Stop the running server, then start it again at the next sync. With no server running it fails and starts nothing. |

## 8. Features

Code: `src/commands/lsp.rs` (the commands), `src/app/lsp_features.rs` (requests and replies),
`src/app/lsp_inlay.rs` (inlay hints), `src/app/lsp_edits.rs` (edits), `src/ui/hover.rs` and
`src/ui/menu.rs` (the layers).

A command only pushes an `LspRequest` to `Editor::lsp_requests`. Without a server for the buffer,
it shows "No language server for this buffer" instead. After the event, `App::sync_lsp` first
sends the document changes, then the requests, so the server always sees the text that the
positions refer to:

```text
gd ──▶ Editor::lsp_requests ──▶ sync_lsp: didChange, then the request
                                    │ pending[(server, id)] = RequestKind
reply ──▶ App::on_reply(kind) ──▶ jump │ quickfix │ popup │ menu │ edits
```

| Keys | Request | Reply |
|---|---|---|
| `gd` `gD` `gy` `gI` | definition, declaration, type definition, implementation | one location: jump (and push the jump list), then `Editor::center_pending` centers the line at the next frame, as `zz` does; several: a picker (see `gr`) titled `definitions`, `declarations`, ... |
| `gr` | references (ADR [0007](adr/0007-gr-is-references.md)) | one location: jump; several: a `references` picker with a preview (`App::open_locations`). Each row is `path:line:col text`, with the path relative to the project root, or `~/…` under the home directory. `<CR>` jumps and pushes the jump list; `<C-s>` and `<C-v>` open a split. The quickfix list also has them, for `]q` and `[q` |
| `K`, `<Space>k` | hover | a Markdown popup (see below); the next key closes it and runs |
| `<Space>r` | rename | the prompt `rename: <word>`; the `WorkspaceEdit` changes each file |
| `<Space>a` | code actions | a numbered menu; a pick applies the edit, then runs the command (`codeAction/resolve` first if the action has neither) |
| `<Space>i` | inlay hints (temporary toggle) | flip hint visibility without changing `Options::inlay_hints`; `<Space>i` again or `<Esc>` restores it |
| `:format`, `:fmt` | formatting | external formatter if configured (`cfg.formatters`), else LSP edits as one undo step (dropped if the text changed) |
| `gq{motion}`, `gqq`, `gq` in visual mode | range formatting | external formatter if configured, else LSP range formatting; without a server, or if the server cannot format a range, reflow the lines to `text_width` or 80 (`src/app/lsp_features.rs:format_range`, `src/commands/operators.rs:reflow_range`) |
| `={motion}`, `==`, `=` in visual mode | range formatting | LSP range formatting; no external formatter runs. If the server is not ready or cannot format a range, vibi indents the lines itself, as without a server (`src/commands/operators.rs:reindent_lines`, [syntax.md](syntax.md#indent)) |
| `<C-x><C-o>`, or typing | completion | a menu filtered by the typed word |
| `<C-k>` (insert) | signature help | the active signature on the message line |

### Format on save

When `Options::auto_format` (`:set autoformat`) is on and `!` is not used (`:w`, `:wq`, `:x`,
`<C-s>`), vibi formats the buffer before writing:

1. If `cfg.formatters` has a `FormatterSpec` for the file's language, vibi runs it synchronously
   when `spec.should_auto_format(options.auto_format)` is true. On failure, vibi leaves the buffer
   intact, writes the file, and shows the formatter's stderr.
2. Otherwise, if a ready language server is attached and does not disable
   `documentFormattingProvider`, `files::write_command` pushes `ExRequest::FormatAndSave`.
   `App::run_format_and_save` syncs pending `didChange` edits, sends `textDocument/formatting`,
   and waits up to 2 seconds (`FORMAT_ON_SAVE_TIMEOUT`).
3. On reply, `App::on_format_on_save` applies the edits if the buffer version has not changed,
   writes the file, and closes or quits if `:wq` or `:x` started the save. If the text changed,
   the server returned an error, the server exited, or the timer expired, vibi skips the stale
   edits and writes the buffer so no edits are lost. If a later `:w!` saved the buffer during the
   wait, vibi drops the first save, and its quit for `:wq`.

`:w!`, `:wq!` and `:x!` bypass auto-format.

### The quickfix list

`Editor::quickfix` holds the locations of the last `gr` (or goto with several results), with the
text of each line. `]q`/`:cnext` and `[q`/`:cprev` go through them and open the files. `:copen`
lists them on the message line, `>` before the current one.

### Workspace edits

`apply_workspace_edit` takes `changes` and `documentChanges`. The edits of one file become one
changeset, so `u` in that buffer undoes them. A file that is not open is read into a new document
that is not shown (`Editor::load_doc`); it is then modified, and `:wa` writes it. Resource
operations (create, rename, delete a file) give an error.

### Completion

- Typing a word char that makes the word 2 chars long, or a trigger char of the server
  (`completionProvider.triggerCharacters`), sends a request. Only one waits at a time.
- If the word under the cursor changed before the reply arrived, the reply is dropped and a new
  request goes out for the current word.
- The menu filters the items by the typed word (case-insensitive prefix). It closes when insert
  mode ends, the cursor moves before the word, or no item matches (`Component::is_stale`).
- `<C-n>`/`<Tab>`/`<Down>` and `<C-p>`/`<S-Tab>`/`<Up>` select, `<CR>` accepts, `<Esc>` closes the
  menu and leaves insert mode. Other keys type as usual.
- Accept replaces the word (from the start of the item's `textEdit`, else the word start) with the
  item's text, and applies its `additionalTextEdits`, as one change of the insert session. So `u`
  after `<Esc>` undoes the typing and the completion together.

### The hover popup

`hover_text` keeps the Markdown of the reply as it is, code fences too. A `MarkedString` with a
`language` becomes a fenced block. `ui::markdown::render_lines` turns the text into rows
(`MdLine`), and `ui::hover::Hover` draws them in a box:

- A fenced block gets the tree-sitter highlights of its language (as in the editor and the picker
  preview), and keeps its indent. Code lines do not wrap: the popup cuts a line that is wider
  than 72 cells (or than the screen) at the border. A fence without a known language is
  plain text with its indent.
- Inline `` `code` `` has the `markup.raw` color. A heading is bold, in the `markup.heading` color.
- A rule (`---`, `***` or `___`) is a row of `─` in the `popup_border` color. It fills the text
  width of the popup, with one blank column at each side, and does not make the popup wider.
- The popup has one blank column inside each side border, and no blank row at the top or bottom.

rust-analyzer sends the module path in its own `rust` fence, so the path line gets the same
colors as a path in the editor.

### Inlay hints

Code: `src/app/lsp_inlay.rs`, `src/editor/inlay.rs`, `src/lsp/protocol.rs:inlay_hints_from`.

Inlay hints are off by default. Turn them on permanently with `:set inlayhints` (`:set ih`) or
`cfg.options.inlay_hints = true` in `user_config.rs`. To peek or hide hints temporarily without
changing the option, press `<Space>i`; press `<Space>i` again or `<Esc>` to restore the configured
state. An explicit `:set inlayhints` or `:set noinlayhints` clears the temporary override.

- **Capability gating:** vibi sends `textDocument/inlayHint` only when the server advertises
  `inlayHintProvider` in `initialize`.
- **Visible range and debouncing:** `src/app/lsp_inlay.rs:sync_inlay_hints` requests the union of
  visible line ranges for each open document. Opening a buffer or toggling hints on sends
  immediately. Edits and scrolls while hints are active debounce for `INLAY_HINT_DEBOUNCE_MS`
  (100 ms). Unchanged `(version, start_line, end_line)` requests are deduplicated.
- **Stale replies and refresh:** `src/app/lsp_inlay.rs:on_inlay_hints` drops replies for an older
  document version, an older request id, or when hints were hidden. `workspace/inlayHint/refresh`
  invalidates the cache and triggers an immediate refresh.
- **Layout and column math:** `VisualLine` (`src/editor/inlay.rs`) is one line with the hints that
  are shown now. `VisualLine::pieces` interleaves real text and virtual hints in one pass.
  `src/ui/editor_view.rs`, `src/editor/view.rs` and `src/app/mouse.rs` all use its methods `col_of`,
  `width`, `spans` and `char_at`, so cursors, syntax colors, selections, search highlights,
  horizontal scrolling, soft-wrap and mouse clicks stay aligned with real text. Hints use
  `Theme::inlay_hint` (`ui.virtual.inlay-hint`).

### A real server

`tests/lsp_real.rs` runs goto, rename and completion against rust-analyzer, and goto against
ruby-lsp (fixture `tests/fixtures/ruby-demo`). The tests are ignored by default; run them with
`cargo test --test lsp_real -- --ignored`. Each server must be on `PATH`. A version manager such
as mise puts `ruby-lsp` on `PATH` only in a shell where it is active; else add its shims
directory to `PATH`. `shots/p2d-lsp.keys` takes the
pictures below with the release binary.

![A diagnostic in the gutter and on the message line](screenshots/p2d-lsp-diagnostic.png)

![The hover popup of `add`](screenshots/p2d-lsp-hover.png)
