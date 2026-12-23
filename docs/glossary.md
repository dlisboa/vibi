# Glossary

Each term has one meaning in the docs, the comments and the code. Use the term as written here.

| Term | Meaning |
|---|---|
| **rope** | The tree that holds the text of a document. vibi uses `ropey::Rope`. See [rope.md](rope.md). |
| **char index** | A position in the rope, counted in Unicode scalar values (`char`) from the start of the document. All positions in `core` and `editor` are char indices. |
| **line**, **col** | A line number and a column, both counted from 0. `col` counts chars, not bytes and not screen cells. |
| **display column** | A column counted in screen cells. A tab and a wide char use more than one cell. |
| **line ending** | `\n` (LF) or `\r\n` (CRLF). In the rope, the text always uses LF. vibi converts CRLF only when it reads or writes a file. |
| **changeset** | A list of ops (`Retain`, `Delete`, `Insert`) that covers the full document and describes one edit. See [rope.md](rope.md). |
| **op** | One element of a changeset. |
| **map** (a position) | Compute where a char index moves after a changeset is applied. |
| **cursor** | A point in the text (`pos`), plus an optional `anchor` for a visual selection, plus `want_col`. |
| **anchor** | The fixed end of a visual selection. It is `None` outside visual modes. |
| **want_col** | The display column that `j` and `k` try to keep. |
| **primary cursor** | The cursor that controls scrolling when there are several cursors. |
| **step** | One undo unit. It can hold many changesets, for example one insert session. |
| **revision** | A node of the undo tree: the text after one step. Revision 0 is the text at load. See [rope.md](rope.md) §7.1. |
| **undo tree** | The revisions of a document. A change after an undo starts a new branch; the old branch stays. |
| **recovery file** | The unsaved text of one buffer, written by the panic hook. See [terminal.md](terminal.md#crash-recovery). |
| **motion** | A command that moves the cursor, for example `w`. |
| **motion kind** | `Exclusive`, `Inclusive` or `Linewise`. It tells an operator which chars to use. |
| **operator** | A command that acts on the text a motion covers, for example `d`. |
| **text object** | A region near the cursor, for example `iw` (inner word). |
| **pending keys** | The keys that `Pending` has received but not yet resolved into an action. |
| **surface** | A grid of cells that the UI draws into. One surface is one frame. |
| **cell** | One screen position: a symbol (one grapheme) and a style. |
| **backend** | The thing that receives a frame: the real terminal or the `TestBackend`. |
| **compositor** | The stack of UI layers (editor view, popups) from Phase 2. |
| **harness** | The headless test driver that runs the real `App` with a `TestBackend`. |
| **snapshot** | A saved text copy of a rendered screen, in `tests/snapshots/`. |
| **project root** | `Document::root`: the directory that the file, grep and workspace symbol pickers search when the document has the focus, and the default root of its language server. Found once when the file opens: the nearest directory above it with `.git` or a `.config` parent, else the working directory. `:cd` does not change it. See [widen.md](widen.md#the-project-root) and [lsp.md](lsp.md#4-the-registry-and-the-handshake). |
