# Syntax highlighting

Code: `src/syntax/mod.rs` (`Syntax`), `src/syntax/languages.rs` (the grammars), `src/ui/highlight.rs`
(the style of each scope), `src/ui/editor_view.rs` (`syntax_styles`, `draw_syntax`). Decision: ADR
[0009](adr/0009-tree-sitter.md).

```text
Document::open ──▶ detect(rules, path, first line) ──▶ Document::set_language(id)
                   1. user rule (Config::filetypes),      stores the id, then
                      if known_id accepts its id          Syntax::parse(text, language id)
                   2. language_for: extension, file name, #! line
Document::apply(cs) ──▶ Syntax::update(cs, old text): InputEdits, then an incremental parse
undo, redo, reload ──▶ Syntax::reparse(text) from nothing
editor_view::render ──▶ Syntax::highlights(text, visible lines) ──▶ Theme::get(scope) ──▶ cells
Document::apply also updates the child layers (below).
```

## Parsing

- `languages::for_id` maps an LSP language id (`rust`, `typescriptreact`, `shellscript`) to a
  grammar. The same ids drive the language servers (`editor::language`).
- The parser reads the rope chunk by chunk (`parse_rope`); there is no `String` copy.
- A text over `MAX_BYTES` (5 MB) gets no tree, and the open message says "too large for syntax
  colors".
- Each query compiles on the first use of its language (`LanguageConfig::query`).

## Embedded languages: layers

A document can hold more than one language. `Syntax` keeps a list of **layers**. Layer 0 is the
tree of the document's language. Each other layer is the tree of one embedded region, with its own
grammar. Code: `src/syntax/layers.rs`, `injections.rs`, `highlight.rs`. Decision: ADR
[0018](adr/0018-injections.md).

```text
layer 0  html         the whole file
layer 1  css          the text of <style>
layer 1  javascript   the text of <script>
```

The injections query of a grammar finds the regions. A child parser gets the region with
`set_included_ranges` and reads the whole rope, so its byte offsets are those of the whole text.
The child layers are searched in turn, so injections nest (Markdown → HTML → JavaScript), to a
depth of 4 (`MAX_DEPTH`).

| Host | Regions |
|---|---|
| HTML | `<style>` as CSS, `<script>` as JavaScript |
| Markdown | fences (by their info string), HTML blocks, front matter, inline text |
| JavaScript, TypeScript, TSX | tagged templates (`` html`…` ``), by the name of the tag |
| Dockerfile | `RUN` commands and heredocs |
| Go | SQL in a string (below) |

Rust and Lua ship an injections query too. vibi does not use them: the Rust one makes a layer of
each macro body. A region whose language has no grammar gives no layer.

The queries follow the tree-sitter names `@injection.content`, `@injection.language`,
`injection.include-children` and `injection.combined`. One difference: `injection.combined` joins
only the contents that have the same parent node (the parts of one template literal), not all the
matches in the file.

**SQL in Go.** `queries/go.injections.scm` is vibi's own query. A raw or plain string is SQL if it
starts with `-- ` (sqlc writes `-- name: GetAuthor :one` first) or with a statement keyword in
capitals: `SELECT`, `INSERT INTO`, `UPDATE … SET`, `DELETE FROM`, `WITH … AS`, `CREATE`, `ALTER
TABLE`, `DROP TABLE`. The grammar is SQLite's (ADR [0019](adr/0019-sql-grammar.md)): in Postgres
SQL, a few constructs (`::`, `ILIKE`, `FOR UPDATE SKIP LOCKED`, `sqlc.arg`) are a local parse error
and have no color.

**Markdown** is two grammars. The block grammar (`tree-sitter-md`) finds headings, lists and code
blocks. In each paragraph and heading it makes an `inline` node and stops. The block injections
query gives each of those nodes to the inline grammar (`markdown_inline`), which finds code spans,
emphasis, strong text and links. `markdown_inline` is not a filetype.

**Updates.** After an edit, `layers::rebuild` runs the injections queries again. A region takes the
old tree of the same grammar at the same start byte:

- no edit touches the region: keep the tree, with no parse;
- else: parse incrementally from the old tree. The inline grammar of Markdown parses from nothing,
  because it gives wrong trees from an old tree.

A text over 512 KB (`MAX_INJECTED_BYTES`) has no child layers: the query reads the whole tree after
each edit.

**Paint order.** A deeper layer paints over its host. A child layer paints only inside its
included ranges. A string color of a host is cut out of those ranges: without the cut, the names
that the inner query leaves plain would look like a string.

## Help windows

`:help` shows each help file as a Markdown document, so it has the layers above: headings, code
spans, indented examples, emphasis. The `|tag|` links are not Markdown. `help::link_spans` finds
them on each line (a bar pair with a tag inside; a table row has none), and `editor_view`
paints them with `markup.link` and an underline, after the syntax spans. `<C-]>` follows them.

## Languages

Rust, TOML, Markdown, JSON, Python, JavaScript, TypeScript and TSX, Go, Bash, C, Lua, HTML, CSS,
YAML, SQL (ADR [0019](adr/0019-sql-grammar.md)), Ruby (ADR [0011](adr/0011-ruby-grammar.md)), Fish and Dockerfile
(ADR [0012](adr/0012-fish-and-dockerfile-grammars.md)). A file gets its language from a user rule
(`cfg.filetypes`, see [configuration.md](configuration.md)), then from its extension, its name
(`Gemfile`, `Dockerfile.dev`) or its `#!` line (`editor::language::detect`).

`Document::language()` is the one answer to "what is the language of this buffer". Only
`Document::set_language` changes it, and that function also parses the text again. These parts
get the language from `doc.language()`, not from the path. Some of them also check that the buffer
has a path:

- the `FileType` segment of the statusline (`ui::statusline::file_type`). A help page shows no
  file type, although its language is `markdown`.
- the sign column (`Editor::update_sign_columns`), for a buffer that has a file.
- the language server: `attach` picks the server of the language, and `didOpen` sends it as the
  `languageId` (`app::lsp`).

Editing commands do not ask for the language of the buffer. A part of the text can be in another
language, so they ask for the language at a position (`editor::embedded`):

| Function | Answer | Users |
|---|---|---|
| `line_language(line)` | the language at the first non-blank char | `gcc`, `gc`, `O`, `=`, `>`, `<`, reflow |
| `language_before(pos)` | the language of the char before the cursor | `<CR>`, `o`, `<Tab>`, a typed `}` |
| `language_at(pos)` | the language of the char | the two above |

`Editor::line_indent` and `indent_style` give the bracket rules (`indent_rules`) and the indent unit
of that language. The indent query comes from the layer (see [Indent](#indent)). The `.editorconfig` and the indent that vibi detects in the file win over the
default of the language (`Options::language_indent`), for all parts of the file.

`gcc` takes one comment style for each block of adjacent lines, from its first non-blank line.
`<script>` and its body then get one kind of comment, and the page stays valid.

The syntax text objects and `]f` search the object queries of all layers. `<C-9>` takes the
smallest larger node of all layers, so it grows through the script and then into the page.

The picker preview has no document. `CachedFile::load` calls `detect` with the same rules
(`Config::filetypes`), so the preview and the buffer agree.

vibi sets the language when a file opens (also a new file and `:e` on the current file), and when
a save gives a buffer its first path (`:w name`, `:wq name`, `:x name`), if the buffer has no
language yet. Edits do not change it: a `#!` line typed later does not change the language.

## Indent

`=`, `o`, `O` and `<CR>` get the indent from `editor::indent` (ADR
[0017](adr/0017-tree-sitter-indent.md)). Each language has a query,
`queries/indent/<lang>.scm`. The captures are in the header of `syntax/indent.rs`.

```text
line ──▶ Indents::hint ──▶ Keep            a string: no change
                        ├─▶ Shift{from}     a comment, <script>: move with line `from`
                        ├─▶ Level{anchor}   the indent of line `anchor`, plus 0 or 1 level
                        └─▶ None            a syntax error: core::indent bracket rules
```

For one line, `hint` walks up from the first token of the line. The first node with an indent capture
that starts on an earlier line gives the anchor. So a line depends on the line that opens its node,
not on the line above it, and one bad line does not move the lines after it. `=` uses the new indent
of an anchor that is in the range.

The queries count one level for each line that opens a node: `foo({` adds one level, not two.

**Layers.** Each layer runs the query of its own language (ADR [0018](adr/0018-injections.md)).
The deepest layer that holds the first token of a line answers, with these rules:

- A string of a host wins: a line of SQL in a Go string does not change.
- The first line of a region keeps its offset from the line before it (`Shift` from the
  `<script>` tag or the fence).
- A line at the top level of a region counts from the first line of the region, not from column 0.
- If a region gives no answer (no query or a syntax error), the nearest host that can answer does.
  CSS in `<style>` moves with the tag, because the HTML query has `@shift` on it. With no answer
  from a host, the bracket rules answer.

`=` also decides which lines it can change for each line, from the language of that line
(`editor::indent::refusal`). In a Markdown file, the prose stays and the Rust in a fence changes.

For a new line there is no token yet. `Syntax::probe` inserts the line break in a copy of the text,
with the name `x` if the line is blank, and parses the copy from the old tree. It parses only the
layer at the cursor. The document does not change. If the answer is column 0 and no multi-line
statement ends there, vibi uses the bracket rules: the text can be an indented fragment.

To add a language, write its query, add it as `indents` to the entry of the language in
`languages::LANGUAGES` and add a test to `tests/syntax_indent.rs`.

## Set the filetype

`:filetype yaml`, `:set ft=yaml` and `:set filetype=yaml` override the language of the current
buffer only. Another buffer with the same extension keeps its language. `:filetype detect` removes
the override. See [ex.md](ex.md#filetype) and ADR
[0014](adr/0014-filetype-override.md).

```text
:filetype yaml ──▶ known_id("yaml") ──▶ Editor::set_filetype
                    unknown: E474         Document::set_language(Some("yaml")): store, parse
                                          clear View::widen of each view of the buffer
                                          a path and a new language: ExRequest::Lsp(Reattach)
```

The new tree drives the colors, widen and narrow, and the syntax text objects at once. An edit
after the override uses the incremental parse of the new grammar. Undo and redo parse the text
again with it.

## Incremental updates

Positions in vibi are chars; tree-sitter uses bytes and (row, byte column) points. `input_edits`
turns a changeset into `InputEdit`s:

1. Walk the ops and collect the changed spans: `(start, old end, inserted text)`, in chars of the
   old text. Adjacent delete and insert ops join into one span.
2. Emit the spans from the end of the text to the start. The tree applies edits one after the other,
   so the text before each edit is still the old text. The new end is the start plus the inserted
   text: its bytes, and its rows and last-line columns.
3. `Tree::edit` with each edit, then parse with the old tree.

`tests/syntax.rs` runs 300 random edits (multibyte text, line breaks, a fixed xorshift seed) and
compares the incremental tree with a fresh parse after each one.

## Highlights

`Syntax::highlights(text, lines)` runs the query of each layer on the byte range of the visible
lines and returns spans in **paint order**: outer layers first; in one layer, wider spans first, so
that an inner node (an escape in a string) is painted
over its parent; for equal spans, the earlier pattern last, because the first pattern in a query
file wins.

`ui::highlight::styled_ranges` maps each span's scope to a style with `Theme::get` (with parent
fallback, `function.method` → `function`). `editor_view` paints the foreground before the cursor
line, selection and search layers. A span that crosses lines is clipped to each line. The picker
preview and the code blocks of Markdown popups read the style of one char with `style_at`.

## Pictures

![Rust in the dark theme](screenshots/p3-theme-dark.png)

![Rust in the light theme](screenshots/p3-theme-light.png)

## Syntax objects and `<C-9>`

Code: `src/syntax/objects.rs`, `src/syntax/queries/*.scm`, `src/commands/objects.rs`.

- **`<C-9>`** uses `SyntaxLadder` when the buffer has a tree: the smallest named node that
  strictly contains the selection (`b` → `b * 2` → `a + b * 2` → the statement → the block → the
  function). Without a tree it uses the text-object ladder (`docs/widen.md`).
- **Text objects** `af if ac ic aa ia a/ i/` come from the text object query of the language
  (`queries/<lang>.scm`, written for vibi: Rust, Python, JavaScript/TypeScript/TSX, Go, C). The
  captures are `@function.outer`, `@function.inner`, `@class.outer`, `@class.inner`,
  `@parameter.inner` and `@comment.outer`. An inner `{ }` body loses its braces, and `aa` adds the
  comma after the parameter (or before the last one) in code, because a plain query cannot.
- `core::textobject::TextObject::Syntax` names these objects. `core` cannot read a tree, so
  `commands::objects::select_object` sends them to `syntax::objects` and the others to
  `core::textobject::select`.
- **Motions** `]f [f ]c [c` go to the start of the next or previous `@function.outer` or
  `@class.outer`.
