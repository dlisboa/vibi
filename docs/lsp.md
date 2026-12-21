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
                                                   server stderr ──▶ ~/Library/Logs/vibi/lsp-<name>.log
```

Each server has a writer thread and a reader thread. They hold no editor state. The main thread
sends a message by a channel send, so a slow server never blocks a key. At the end of the stream
the reader sends `LspEvent::Exited`; the app shows "The <name> language server exited", detaches
only that server and removes only its diagnostics.

A `Spawner` starts a server and returns its streams (`Connection`). The app uses
`process_spawner`, which looks up the program on `PATH` and runs it in the server root. Tests
use `testing::fake_lsp::FakeLsp`, a server in a thread of the test process that talks over two
`std::io::pipe`s. So the tests need no server program, and they run the real client code.

## 4. The registry and the handshake

Code: `src/lsp/registry.rs`, `src/config/lsp.rs`.

`Registry::ensure_for(language, path, project_root)` returns all servers for a file, in
`cfg.lsp.servers` order. A buffer can attach several servers at once, for example an LSP server
and a linter, formatter or spell checker. The app gives the project root of the document
(`Document::root`, see [widen.md](widen.md#the-project-root)).

1. Take every `ServerSpec` of the language, in order (`cfg.lsp.servers`).
2. Check `ServerSpec::fallback_group`. If a server in the same fallback group already attached to
   the file, skip this spec. Specs with `fallback_group: None` attach concurrently alongside every
   other matching server.
3. Find the root with `server_root`:
   - Usually the root is the project root. Thus all files of one project share one server, and
     the server gets the project root as `rootUri`. For a Rust workspace, the server root is the
     workspace, not the crate of the file.
   - A monorepo is the exception. If the spec has root markers and none of them is directly in
     the project root, the root is the nearest directory above the file with a marker of the
     spec, else the directory of the file. `.git` does not count for this test. For example,
     `mono/.git` and `mono/tool/Cargo.toml` give the root `mono/tool` to `mono/tool/src/main.rs`.
   - A file outside its project root (the root came from the working directory) also uses the
     nearest marker.
4. If a live server for `(spec, root)` exists, reuse it. Else start one. If it does not start
   (the program is not on `PATH`), remember the failure and continue with the next spec.

`LspConfig::defaults` has the default specs. Fallback groups prevent mutually exclusive full LSPs
from double-attaching: Python uses group `"python"` (`basedpyright-langserver`, then
`pyright-langserver`) and Ruby uses group `"ruby"` (`ruby-lsp`, then `solargraph stdio`). Both
Ruby servers use the root markers `Gemfile`, `.ruby-version`, `Rakefile` and `.git`.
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

A document keeps per-server sync state in `Document::lsp: Vec<DocLsp>`, ordered by
`LspConfig::servers`. `Document::apply` records each changeset with the text before it on every
attached `DocLsp` (a rope clone is O(1)). Undo, redo and reload record `LspChange::Full`, because
their changesets have no old text.

After each event, `App::sync_lsp` compares each document with every attached server:

| Document state | Sent |
|---|---|
| a path and a language, not yet checked | attach all matching servers (`Registry::ensure_for`) |
| server ready, not opened (`version == 0`) | `didOpen`, version 1 |
| changes recorded on that server | one `didChange` in that server's `positionEncoding`, version + 1 |
| saved | `didSave` to every open server |
| the document is gone | `didClose` to every server that had it open |

Changes wait per server until that server is ready, so every position uses the `positionEncoding`
that the server negotiated.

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

`Document` stores diagnostics per server (`diagnostics_by_server`) and rebuilds the sorted merged
list `Document::diagnostics` whenever a server publishes or exits. `textDocument/publishDiagnostics`
replaces only the entries of the publishing server, so an empty list from one server never clears
another server's diagnostics. When a server exits or stops, only its diagnostics are removed. Each
`Diagnostic` has a char range, and `Document::apply` maps both `diagnostics` and
`diagnostics_by_server` through every edit.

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
| `vibi --health` | Each server: found on `PATH` or not, its languages, its fallback group if any, and its root for the current directory (the `server_root` rule, with the project root of the current directory). |
| `:lsp-log [name]` | Open the log (`~/Library/Logs/vibi/lsp-<name>.log`) of the named server, or the first attached server of this buffer (noting any others). |
| `:lsp-stop [name]` | Stop the named server, or all servers attached to this buffer (`shutdown`, `exit`). Stopped servers stay off until `:lsp-start`. |
| `:lsp-start [name]` | Start the named server, or all matching servers for this buffer that are not running. Clears earlier start failures first. |
| `:lsp-restart [name]` | Stop the named running server (or all running servers of this buffer) and start only those specs again. With no server running it fails and starts nothing. |

## 8. Features

Code: `src/commands/lsp.rs` (the commands), `src/app/lsp_features.rs` (requests and replies),
`src/app/lsp_edits.rs` (edits), `src/ui/hover.rs` and `src/ui/menu.rs` (the layers).

A command only pushes an `LspRequest` to `Editor::lsp_requests`. Without a server for the buffer,
it shows "No language server for this buffer" instead. After the event, `App::sync_lsp` first
sends the document changes, then the requests, so every server sees the text that the positions
refer to.

Requests route across attached servers by advertised `ServerCapabilities` in `LspConfig::servers`
order:

- **Single-response requests** (`definition`, `declaration`, `typeDefinition`, `implementation`,
  `hover`, `rename`, `formatting`, `rangeFormatting`, `signatureHelp`) go to the first ready
  attached server that advertises the capability.
- **Multi-result requests** (`references`, `codeAction`, `completion`, `documentSymbol`) fan out
  to every ready attached server that advertises the capability. Replies wait in a `PendingBatch`
  and merge in server order once all servers reply (or exit). Each completion item and code action
  remembers its originating server and applies edits with that server's `positionEncoding`.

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
| `:format`, `:fmt` | formatting | the edits, as one undo step; dropped if the text changed since the request |
| `gq{motion}` | range formatting | as above, or a message if the server cannot format a range |
| `={motion}`, `==`, `=` in visual mode | range formatting | as `gq`. If the server is not ready or cannot format a range, the lines get the indent of the line above, as without a server (`App::reindent`) |
| `<C-x><C-o>`, or typing | completion | a menu filtered by the typed word |
| `<C-k>` (insert) | signature help | the active signature on the message line |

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

### A real server

`tests/lsp_real.rs` runs goto, rename and completion against rust-analyzer, and goto against
ruby-lsp (fixture `tests/fixtures/ruby-demo`). The tests are ignored by default; run them with
`cargo test --test lsp_real -- --ignored`. Each server must be on `PATH`. A version manager such
as mise puts `ruby-lsp` on `PATH` only in a shell where it is active; else add its shims
directory to `PATH`. `shots/p2d-lsp.keys` takes the
pictures below with the release binary.

![A diagnostic in the gutter and on the message line](screenshots/p2d-lsp-diagnostic.png)

![The hover popup of `add`](screenshots/p2d-lsp-hover.png)
