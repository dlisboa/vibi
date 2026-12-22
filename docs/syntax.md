# Syntax highlighting

Code: `src/syntax/mod.rs` (`Syntax`), `src/syntax/languages.rs` (lookup and cache),
`src/syntax/loader.rs` (`dlopen` loader), `src/syntax/registry.rs` (grammar catalog),
`src/syntax/builder.rs` (pack compiler), `src/ui/editor_view.rs` (`syntax_styles`, `draw_syntax`).
Decisions: ADR [0009](adr/0009-tree-sitter.md), ADR [0015](adr/0015-runtime-grammars.md).

```text
Document::open ──▶ language_for(path, first line) ──▶ Syntax::open(text, language id)
Document::apply(cs) ──▶ Syntax::update(cs, old text): InputEdits, then an incremental parse
undo, redo, reload ──▶ Syntax::reparse(text) from nothing
editor_view::render ──▶ Syntax::highlights(text, visible lines) ──▶ Theme::get(scope) ──▶ cells
```

## Runtime grammar packs

By default vibi embeds no tree-sitter grammars (`default = []`), keeping the release binary under
3 MB. Grammars load dynamically at run time from shared library packs in
`~/Library/Application Support/vibi/grammars/` (or `VIBI_GRAMMARS_DIR`):

```text
~/Library/Application Support/vibi/grammars/
    rust/       parser.dylib   highlights.scm
    markdown/   parser.dylib   inline.dylib   highlights.scm   inline.scm
    toml/       parser.dylib   highlights.scm
```

Lookup order for an LSP language id (`languages::for_id_result`):

1. The in-memory cache of loaded languages.
2. A static grammar compiled into the binary (`--features static-grammars` or `lang-<name>`).
3. A pack in the grammars directory. For languages outside the built-in catalog (for example
   `cpp`), vibi checks `<grammars_dir>/<id>/parser.dylib` (`tree_sitter_<id>`) and
   `<grammars_dir>/<id>/highlights.scm`.

Build packs in two ways (both use `src/syntax/builder.rs`):

- `cargo xtask grammars [NAME ...]`: compiles packs in parallel from Cargo's local registry cache
  (or upstream git with `--git`) and warms each `.dylib` so macOS caches its ad-hoc signature.
- `:grammar install [NAME ... | all]`: builds packs in the background and highlights open buffers
  as soon as each pack finishes. `:grammar list` and `vibi --health` show what is installed;
  `:grammar remove` deletes packs.

## Parsing

- `languages::for_id` maps an LSP language id (`rust`, `typescriptreact`, `shellscript`) to a
  grammar. The same ids drive the language servers (`editor::language`).
- The parser reads the rope chunk by chunk (`parse_rope`); there is no `String` copy.
- A text over `MAX_BYTES` (5 MB) gets no tree, and the open message says "too large for syntax
  colors".
- Each language loads and compiles its query on first use (`LanguageConfig::query`). On first load
  of a language, `compile_and_parse_parallel` overlaps query compilation with parsing (for files
  at least 4 KB) and with Markdown's inline query compilation. In terminal mode,
  `setup_terminal_and_editor` also overlaps file open and syntax parsing with the terminal
  background probe.

## Markdown: two layers

The Markdown grammar is two grammars. The block grammar (`tree-sitter-md`) finds headings, lists and
code blocks. In each paragraph and heading it makes an `inline` node and stops. The inline grammar
reads the text of those nodes: code spans, emphasis, strong text and links. Code: `src/syntax/inline.rs`.

1. After each parse of the block tree, `Inline::reparse` collects the byte ranges of all `inline`
   nodes.
2. The inline parser gets the ranges with `set_included_ranges` and parses the whole rope. It sees
   only those ranges, so its byte offsets are those of the whole text.
3. `Syntax::highlights` runs the inline query on the inline tree and joins the captures. Their
   indices start after those of the block query (`Syntax::scope` knows the split). On an equal
   span the inline layer is painted last.

The inline tree parses again from nothing after each edit, because the ranges move. A text over
512 KB (`inline::MAX_BYTES`) has no inline layer: headings and blocks still have colors.

The queries of the grammar crate use the names of Neovim. `Syntax::scope` maps them to the
`markup.*` scopes of the theme (`docs/themes.md`).

## Help windows

`:help` shows each help file as a Markdown document, so it has the layers above: headings, code
spans, indented examples, emphasis. The `|tag|` links are not Markdown. `help::link_spans` finds
them on each line (a bar pair with a tag inside; a table row has none), and `editor_view`
paints them with `markup.link` and an underline, after the syntax spans. `<C-]>` follows them.

## Languages

Rust, TOML, Markdown, JSON, Python, JavaScript, TypeScript and TSX, Go, Bash, C, Lua, HTML, CSS,
YAML, Ruby (ADR [0011](adr/0011-ruby-grammar.md)), Fish and Dockerfile
(ADR [0012](adr/0012-fish-and-dockerfile-grammars.md)). A file gets its language from its extension,
its name (`Gemfile`, `Dockerfile.dev`) or its `#!` line (`editor::language`).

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

`Syntax::highlights(text, lines)` runs the query on the byte range of the visible lines and returns
spans in **paint order**: wider spans first, so that an inner node (an escape in a string) is painted
over its parent; for equal spans, the earlier pattern last, because the first pattern in a query
file wins.

`editor_view` maps each span's capture name to a style with `Theme::get` (with parent fallback,
`function.method` → `function`) and paints the foreground before the cursor line, selection and
search layers. A span that crosses lines is clipped to each line.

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
