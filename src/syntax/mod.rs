//! Syntax trees with tree-sitter, for highlighting (and in Task 3.3, for
//! syntax text objects).
//!
//! ```text
//! Document::open ──▶ Syntax::parse(text, language id)
//! Document::apply(cs) ──▶ Syntax::update(cs, old, new): InputEdits, then an incremental reparse
//! editor_view ──▶ Syntax::highlights(text, visible lines) ──▶ Theme::get(scope)
//! ```
//!
//! Positions in vibi are char indices; tree-sitter uses bytes. `update`
//! converts each edit of the changeset with the old and new rope. The
//! parser reads the rope chunk by chunk, so no `String` copy is made.
//!
//! Parsing runs on the main thread. A file over `MAX_BYTES` gets no
//! syntax tree.

pub mod builder;
mod inline;
pub mod languages;
pub mod loader;
pub mod objects;
pub mod registry;

use std::ops::Range;

use ropey::Rope;
use tree_sitter::{InputEdit, Parser, Point, QueryCursor, StreamingIterator, Tree};

use crate::core::changeset::{ChangeSet, Op};
use languages::{LanguageConfig, LookupError, for_id_result};

/// The largest file that gets a syntax tree (5 MB).
pub const MAX_BYTES: usize = 5 << 20;

/// The syntax tree of one document.
pub struct Syntax {
    config: &'static LanguageConfig,
    parser: Parser,
    tree: Tree,
    /// The second layer of Markdown, `None` for the other languages.
    inline: Option<inline::Inline>,
}

impl std::fmt::Debug for Syntax {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Syntax")
            .field("language", &self.config.ids)
            .finish_non_exhaustive()
    }
}

/// One highlighted span, in chars. `capture` names the scope (`scope`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Highlight {
    /// The first char.
    pub start: usize,
    /// The char after the last one.
    pub end: usize,
    /// The capture index in the query.
    pub capture: u32,
}

/// The result of trying to parse a document for a language id.
#[derive(Debug)]
pub enum ParseOutcome {
    /// Parsed cleanly with an active syntax tree.
    Parsed(Syntax),
    /// The file exceeds [`MAX_BYTES`].
    TooLarge,
    /// A known catalog language whose pack is not installed yet.
    NotInstalled(&'static str),
    /// A pack is on disk but failed to load or compile.
    LoadError(String),
    /// A language with no grammar in the catalog or on disk.
    NoGrammar,
}

impl Syntax {
    /// Parse `text` as the language with LSP id `language`. `None` for a
    /// language without an available grammar, or a text over `MAX_BYTES`.
    pub fn parse(text: &Rope, language: &str) -> Option<Syntax> {
        match Self::open(text, language) {
            ParseOutcome::Parsed(syntax) => Some(syntax),
            _ => None,
        }
    }

    /// Parse `text` as `language`, reporting why no syntax tree was built
    /// so `Document::open` can tell the user when a grammar is missing.
    pub fn open(text: &Rope, language: &str) -> ParseOutcome {
        if text.len_bytes() > MAX_BYTES {
            return if languages::for_id(language).is_some() {
                ParseOutcome::TooLarge
            } else {
                ParseOutcome::NoGrammar
            };
        }
        let config = match for_id_result(language) {
            Ok(config) => config,
            Err(LookupError::Unknown) => return ParseOutcome::NoGrammar,
            Err(LookupError::NotInstalled(pack)) => return ParseOutcome::NotInstalled(pack),
            Err(LookupError::Load(err)) => return ParseOutcome::LoadError(err.to_string()),
        };
        if crate::startup::is_on() {
            crate::startup::mark(&format!("syntax: {language} grammar loaded"));
        }
        match Self::parse_with_config(text, config, language) {
            Some(syntax) => ParseOutcome::Parsed(syntax),
            None => {
                ParseOutcome::LoadError(format!("{language} highlight query failed to compile"))
            }
        }
    }

    /// Parse `text` with a resolved `LanguageConfig`.
    ///
    /// On the first load of a grammar, overlaps highlight query compilation
    /// with parsing (for files >= 4 KB) and with Markdown's inline query
    /// compilation so startup pays only the slower step.
    pub fn parse_with_config(
        text: &Rope,
        config: &'static LanguageConfig,
        language: &str,
    ) -> Option<Syntax> {
        let has_inline = config.inline_language().is_some();
        let overlap = !config.has_compiled_query() && (has_inline || text.len_bytes() >= 4096);
        let (parser, tree) = if overlap {
            compile_and_parse_parallel(text, config, language, has_inline)?
        } else {
            config.query()?;
            mark_if_on(language, "query compiled");
            let (parser, tree) = parse_new(text, config)?;
            mark_if_on(language, "text parsed");
            (parser, tree)
        };
        let mut syntax = Syntax {
            config,
            parser,
            tree,
            inline: inline::Inline::new(config),
        };
        syntax.reparse_inline(text);
        Some(syntax)
    }

    /// Apply `cs` (which changed `old` into `new`) to the tree, and parse
    /// again from the old tree.
    pub fn update(&mut self, cs: &ChangeSet, old: &Rope, new: &Rope) {
        for edit in input_edits(cs, old) {
            self.tree.edit(&edit);
        }
        self.reparse(new, true);
    }

    /// Parse `text` again: from the old tree if `incremental`, else from
    /// nothing (after undo and redo, which have no single changeset).
    pub fn reparse(&mut self, text: &Rope, incremental: bool) {
        let old = incremental.then_some(&self.tree);
        if let Some(tree) = parse_rope(&mut self.parser, text, old) {
            self.tree = tree;
        }
        self.reparse_inline(text);
    }

    /// Parse the second layer again, from the new block tree.
    fn reparse_inline(&mut self, text: &Rope) {
        if let Some(inline) = &mut self.inline {
            inline.reparse(&self.tree, text);
        }
    }

    /// The highlights on `lines`, in paint order: wider spans first, so that
    /// an inner span (an escape in a string) is painted over its parent;
    /// for the same span, the inline layer of Markdown last, and then the
    /// earlier pattern of the query last, because it wins.
    ///
    /// The captures of the inline layer have the indices after those of
    /// the main query (see `scope`).
    pub fn highlights(&self, text: &Rope, lines: Range<usize>) -> Vec<Highlight> {
        let last = text.len_lines();
        let start = text.line_to_byte(lines.start.min(last));
        let end = text.line_to_byte(lines.end.min(last));
        let mut found = Vec::new();
        if let Some(query) = self.config.query() {
            let root = self.tree.root_node();
            collect(query, root, text, start..end, 0, &mut found);
        }
        if let Some((query, tree)) = self.inline_layer() {
            let offset = self.main_names().len();
            let before = found.len();
            collect(query, tree.root_node(), text, start..end, 1, &mut found);
            for span in &mut found[before..] {
                span.capture += u32::try_from(offset).unwrap_or(0);
            }
        }
        found.sort_by_key(|f| {
            (
                std::cmp::Reverse(f.end - f.start),
                f.layer,
                std::cmp::Reverse(f.pattern),
            )
        });
        found
            .into_iter()
            .map(|f| Highlight {
                start: f.start,
                end: f.end,
                capture: f.capture,
            })
            .collect()
    }

    /// The query and the tree of the inline layer, if there is one.
    fn inline_layer(&self) -> Option<(&tree_sitter::Query, &Tree)> {
        let tree = self.inline.as_ref()?.tree()?;
        Some((self.config.inline_query()?, tree))
    }

    /// The capture names of the main query.
    fn main_names(&self) -> &'static [&'static str] {
        self.config.query().map_or(&[][..], |q| q.capture_names())
    }

    /// The scope name of a capture: `keyword`, `function.method`. The
    /// names of Neovim (`text.title`) become the names of vibi
    /// (`markup.heading`).
    pub fn scope(&self, capture: u32) -> &'static str {
        let main = self.main_names();
        let Ok(i) = usize::try_from(capture) else {
            return "";
        };
        let name = match i.checked_sub(main.len()) {
            None => main.get(i).copied(),
            Some(j) => self
                .config
                .inline_query()
                .and_then(|q| q.capture_names().get(j).copied()),
        };
        name.map_or("", canonical_scope)
    }

    /// The tree as an S-expression, for tests.
    pub fn sexp(&self) -> String {
        self.tree.root_node().to_sexp()
    }

    /// The tree.
    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    /// True if char position `pos` sits strictly inside a string literal node.
    pub fn is_in_string(&self, text: &Rope, pos: usize) -> bool {
        let byte = text.char_to_byte(pos.min(text.len_chars()));
        let mut node = self.tree.root_node().descendant_for_byte_range(byte, byte);
        while let Some(n) = node {
            let kind = n.kind();
            if kind.contains("string")
                && !kind.contains("comment")
                && byte > n.start_byte()
                && byte < n.end_byte()
            {
                return true;
            }
            node = n.parent();
        }
        false
    }
}

/// One capture found by a query, in chars. `layer` is 0 for the main tree
/// and 1 for the inline tree.
struct Found {
    start: usize,
    end: usize,
    layer: u8,
    pattern: usize,
    capture: u32,
}

/// Add the captures of `query` in `bytes` to `out`.
fn collect(
    query: &tree_sitter::Query,
    root: tree_sitter::Node,
    text: &Rope,
    bytes: Range<usize>,
    layer: u8,
    out: &mut Vec<Found>,
) {
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(bytes);
    let provider = |node: tree_sitter::Node| {
        text.byte_slice(node.byte_range())
            .chunks()
            .map(str::as_bytes)
    };
    let mut matches = cursor.matches(query, root, provider);
    while let Some(m) = matches.next() {
        for c in m.captures() {
            if is_hint(query.capture_names()[c.index as usize]) {
                continue;
            }
            let range = c.node.byte_range();
            out.push(Found {
                start: text.byte_to_char(range.start),
                end: text.byte_to_char(range.end),
                layer,
                pattern: m.pattern_index,
                capture: c.index,
            });
        }
    }
}

/// A capture that is a hint for other tools (spell checking), not a color.
fn is_hint(name: &str) -> bool {
    matches!(name, "spell" | "nospell")
}

/// The vibi scope for a capture name. The Markdown queries of the grammar
/// crate use the names of Neovim.
pub fn canonical_scope(name: &'static str) -> &'static str {
    match name {
        "text.title" => "markup.heading",
        "text.literal" => "markup.raw",
        "text.emphasis" => "markup.italic",
        "text.strong" => "markup.bold",
        "text.reference" => "markup.link",
        "text.uri" => "markup.link.url",
        "escape" => "string.escape",
        other => other,
    }
}

/// Record a syntax startup mark when `--startuptime` is enabled.
fn mark_if_on(language: &str, step: &str) {
    if crate::startup::is_on() {
        crate::startup::mark(&format!("syntax: {language} {step}"));
    }
}

/// Create a fresh parser for `config` and parse `text`.
fn parse_new(text: &Rope, config: &'static LanguageConfig) -> Option<(Parser, Tree)> {
    let mut parser = Parser::new();
    parser.set_language(&config.language).ok()?;
    let tree = parse_rope(&mut parser, text, None)?;
    Some((parser, tree))
}

/// Compile the main highlight query, optional inline query, and initial
/// syntax tree concurrently.
fn compile_and_parse_parallel(
    text: &Rope,
    config: &'static LanguageConfig,
    language: &str,
    has_inline: bool,
) -> Option<(Parser, Tree)> {
    std::thread::scope(|scope| {
        let inline_job = has_inline.then(|| scope.spawn(|| config.inline_query()));
        let parse_job = scope.spawn(|| {
            let parsed = parse_new(text, config);
            mark_if_on(language, "text parsed");
            parsed
        });
        let query_ok = config.query().is_some();
        mark_if_on(language, "query compiled");
        let parsed = parse_job.join().ok().flatten();
        if let Some(job) = inline_job {
            let _ = job.join();
        }
        query_ok.then_some(parsed).flatten()
    })
}

/// Parse `text`, reading it chunk by chunk.
fn parse_rope(parser: &mut Parser, text: &Rope, old: Option<&Tree>) -> Option<Tree> {
    let mut read = |byte: usize, _: Point| -> &[u8] {
        if byte >= text.len_bytes() {
            return &[];
        }
        let (chunk, start, _, _) = text.chunk_at_byte(byte);
        &chunk.as_bytes()[byte - start..]
    };
    parser.parse_with_options(&mut read, old, None)
}

/// The tree-sitter edits of `cs`, from the end of the text to the start.
/// The tree applies the edits one after the other, so each edit is in
/// the text as it is then: positions before it are still those of `old`,
/// and its new end is its start plus the inserted text.
fn input_edits(cs: &ChangeSet, old: &Rope) -> Vec<InputEdit> {
    let mut at = 0;
    let mut spans: Vec<(usize, usize, String)> = Vec::new();
    for op in cs.ops() {
        let (end, text) = match op {
            Op::Retain(n) => {
                at += n;
                continue;
            }
            Op::Delete(n) => (at + n, ""),
            Op::Insert(s) => (at, s.as_str()),
        };
        match spans.last_mut() {
            Some(last) if last.1 == at => {
                last.1 = end;
                last.2.push_str(text);
            }
            _ => spans.push((at, end, text.to_string())),
        }
        at = end;
    }
    spans
        .into_iter()
        .rev()
        .map(|(start, end, text)| input_edit(old, start, end, &text))
        .collect()
}

/// The edit that replaces chars `start..end` of `old` with `text`.
fn input_edit(old: &Rope, start: usize, end: usize, text: &str) -> InputEdit {
    let point = |c: usize| {
        let line = old.char_to_line(c);
        Point {
            row: line,
            column: old.char_to_byte(c) - old.line_to_byte(line),
        }
    };
    let start_position = point(start);
    let new_end_position = match text.rfind('\n') {
        Some(i) => Point {
            row: start_position.row + text.matches('\n').count(),
            column: text.len() - i - 1,
        },
        None => Point {
            row: start_position.row,
            column: start_position.column + text.len(),
        },
    };
    let start_byte = old.char_to_byte(start);
    InputEdit {
        start_byte,
        old_end_byte: old.char_to_byte(end),
        new_end_byte: start_byte + text.len(),
        start_position,
        old_end_position: point(end),
        new_end_position,
    }
}
