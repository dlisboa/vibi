//! Syntax trees with tree-sitter, for highlighting (and in Task 3.3, for
//! syntax text objects).
//!
//! ```text
//! Document::set_language(language id) ──▶ Syntax::parse(text, language id)
//! Document::apply(cs) ──▶ Syntax::update(cs, old, new): InputEdits, then an incremental reparse
//! editor_view ──▶ Syntax::highlights(text, visible lines) ──▶ Theme::get(scope)
//! ```
//!
//! A document can hold more than one language (`layers`): CSS and
//! JavaScript in HTML, a fence in Markdown. The injections query of each
//! grammar finds them (`injections`).
//!
//! Positions in vibi are char indices; tree-sitter uses bytes. `update`
//! converts each edit of the changeset with the old and new rope. The
//! parser reads the rope chunk by chunk, so no `String` copy is made.
//!
//! Parsing runs on the main thread. A file over `MAX_BYTES` gets no
//! syntax tree.

mod highlight;
pub mod indent;
mod injections;
pub mod languages;
mod layers;
pub mod objects;

use std::ops::Range;

use ropey::Rope;
use tree_sitter::{
    InputEdit, Node, Parser, Point, Query, QueryCursor, QueryMatch, StreamingIterator, Tree,
};

use crate::core::changeset::{ChangeSet, Op};
pub use highlight::canonical_scope;
use languages::{MARKDOWN_INLINE, for_id};
use layers::Layer;
pub use layers::MAX_INJECTED_BYTES;

/// The largest file that gets a syntax tree (5 MB).
pub const MAX_BYTES: usize = 5 << 20;

/// The syntax trees of one document: its language and those inside it.
pub struct Syntax {
    parser: Parser,
    /// The parser of the embedded layers.
    child: Parser,
    /// The layer of the document's language first (`layers`).
    layers: Vec<Layer>,
}

impl std::fmt::Debug for Syntax {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Syntax")
            .field("language", &self.layers[0].config.ids)
            .field("layers", &self.layers.len())
            .finish_non_exhaustive()
    }
}

/// One highlighted span, in chars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Highlight {
    /// The first char.
    pub start: usize,
    /// The char after the last one.
    pub end: usize,
    /// The theme scope: `keyword`, `function.method`.
    pub scope: &'static str,
}

impl Syntax {
    /// Parse `text` as the language with LSP id `language`. `None` for a
    /// language without a grammar, or a text over `MAX_BYTES`.
    pub fn parse(text: &Rope, language: &str) -> Option<Syntax> {
        if text.len_bytes() > MAX_BYTES {
            return None;
        }
        let config = for_id(language)?;
        config.query()?;
        if crate::startup::is_on() {
            crate::startup::mark(&format!("syntax: {language} grammar and queries loaded"));
        }
        let mut parser = Parser::new();
        parser.set_language(&config.language).ok()?;
        let tree = parse_rope(&mut parser, text, None)?;
        if crate::startup::is_on() {
            crate::startup::mark(&format!("syntax: {language} text parsed"));
        }
        let mut syntax = Syntax {
            parser,
            child: Parser::new(),
            layers: vec![Layer {
                config,
                depth: 0,
                tree,
            }],
        };
        layers::rebuild(&mut syntax.layers, &mut syntax.child, text, &[]);
        Some(syntax)
    }

    /// Apply `cs` (which changed `old` into `new`) to the trees, and parse
    /// again from the old trees.
    pub fn update(&mut self, cs: &ChangeSet, old: &Rope, new: &Rope) {
        for edit in input_edits(cs, old) {
            for layer in &mut self.layers {
                layer.tree.edit(&edit);
            }
        }
        if let Some(tree) = parse_rope(&mut self.parser, new, Some(&self.layers[0].tree)) {
            self.layers[0].tree = tree;
        }
        let changed = changed_bytes(cs, new);
        layers::rebuild(&mut self.layers, &mut self.child, new, &changed);
    }

    /// Parse `text` again from nothing (after undo and redo, which have no
    /// single changeset).
    pub fn reparse(&mut self, text: &Rope) {
        if let Some(tree) = parse_rope(&mut self.parser, text, None) {
            self.layers[0].tree = tree;
        }
        self.layers.truncate(1);
        layers::rebuild(&mut self.layers, &mut self.child, text, &[]);
    }

    /// The highlights on `lines`, in paint order: the layers from the
    /// outside in; in one layer wider spans first, so that an inner span
    /// (an escape in a string) is painted over its parent; for the same
    /// span, the earlier pattern of the query last, because it wins.
    pub fn highlights(&self, text: &Rope, lines: Range<usize>) -> Vec<Highlight> {
        highlight::highlights(&self.layers, text, lines)
    }

    /// The embedded language at char `pos`: the id of the deepest layer
    /// there. `None` if `pos` is in the document's own language.
    pub fn embedded_language(&self, text: &Rope, pos: usize) -> Option<&'static str> {
        let layer = self.layer_at(text, pos);
        (layer.depth > 0).then(|| layer.config.ids[0])
    }

    /// The deepest layer that holds char `pos`. The inline layers of
    /// Markdown do not count: they are a part of Markdown.
    fn layer_at(&self, text: &Rope, pos: usize) -> &Layer {
        let byte = text.char_to_byte(pos.min(text.len_chars()));
        (self.layers.iter().rev())
            .find(|l| l.config.ids[0] != MARKDOWN_INLINE && l.contains(byte))
            .unwrap_or(&self.layers[0])
    }

    /// The trees as S-expressions, one line for each layer, for tests.
    pub fn sexp(&self) -> String {
        let lines: Vec<String> = (self.layers.iter())
            .map(|l| format!("{} {}", l.config.ids[0], l.tree.root_node().to_sexp()))
            .collect();
        lines.join("\n")
    }

    /// The tree of the document's language.
    pub fn tree(&self) -> &Tree {
        &self.layers[0].tree
    }

    /// True if char position `pos` sits strictly inside a string literal
    /// node of the language at `pos`.
    pub fn is_in_string(&self, text: &Rope, pos: usize) -> bool {
        let byte = text.char_to_byte(pos.min(text.len_chars()));
        let root = self.layer_at(text, pos).tree.root_node();
        let mut node = root.descendant_for_byte_range(byte, byte);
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

/// The byte spans of `new` that `cs` wrote. A deletion is an empty span.
fn changed_bytes(cs: &ChangeSet, new: &Rope) -> Vec<(usize, usize)> {
    let mut at = 0;
    let mut out = Vec::new();
    for op in cs.ops() {
        let len = match op {
            Op::Retain(n) => {
                at += n;
                continue;
            }
            Op::Delete(_) => 0,
            Op::Insert(s) => s.chars().count(),
        };
        out.push((new.char_to_byte(at), new.char_to_byte(at + len)));
        at += len;
    }
    out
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

/// Call `each` with every match of `query` in `tree`, the tree of `text`.
/// With `bytes`, only with the matches that intersect that range.
fn each_match<'tree>(
    query: &Query,
    tree: &'tree Tree,
    text: &Rope,
    bytes: Option<Range<usize>>,
    mut each: impl FnMut(&QueryMatch<'_, 'tree>),
) {
    let mut cursor = QueryCursor::new();
    if let Some(bytes) = bytes {
        cursor.set_byte_range(bytes);
    }
    let node_text = |node: Node| {
        text.byte_slice(node.byte_range())
            .chunks()
            .map(str::as_bytes)
    };
    let mut matches = cursor.matches(query, tree.root_node(), node_text);
    while let Some(m) = matches.next() {
        each(m);
    }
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
