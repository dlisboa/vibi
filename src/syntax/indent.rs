//! The indent of a line, from the syntax tree and the indent query of the
//! language (`queries/indent/<lang>.scm`).
//!
//! A query has these captures:
//!
//! - `@indent`: the later lines of the node are one level deeper than its
//!   first line;
//! - `@indent.body`: the same, but the level counts from the first line of
//!   the parent node, as for the `{ }` block of an `if` with a condition on
//!   two lines. It wins over `@indent`;
//! - `@indent.operand`: the same as `@indent`, but not for a node that is
//!   first on its line. Another node indented that line, so `a &&` and `b`
//!   stay in one column;
//! - `@outdent`: a line that starts with the node gets no extra level;
//! - `@keep`: the later lines of the node do not change (strings);
//! - `@verbatim`: no line of the node changes (the body of a heredoc);
//! - `@shift`: the later lines of the node move with its first line
//!   (comments, the content of `<script>`).
//!
//! For one line, walk up from its first token. The first node that has a
//! capture and starts on an earlier line gives the answer. Thus a line
//! depends on the line that opens its node, not on the line above it.
//!
//! Each layer has its own query (`syntax::layers`). The deepest layer that
//! holds the line answers, with two rules for a region:
//!
//! - a line in a string of a host does not change (SQL in a Go string);
//! - the first line of the region keeps its offset from the line before it
//!   (the `<script>` tag, the fence), and the other lines count from it.
//!
//! If a region cannot answer (no query, a syntax error), its host does: in
//! HTML, `<style>` keeps its indent relative to the tag.

use std::collections::HashMap;
use std::ops::Range;

use ropey::Rope;
use tree_sitter::{Node, Parser, QueryCursor, StreamingIterator, Tree};

use super::languages::MARKDOWN_INLINE;
use super::layers::Layer;
use super::{Syntax, input_edits, parse_rope};
use crate::core::changeset::ChangeSet;
use crate::core::indent::Hint;

/// The captures that one node has.
#[derive(Debug, Clone, Copy, Default)]
#[allow(clippy::struct_excessive_bools, reason = "one flag for each capture")]
struct Marks {
    indent: bool,
    body: bool,
    operand: bool,
    outdent: bool,
    keep: bool,
    verbatim: bool,
    shift: bool,
}

impl Marks {
    fn add(&mut self, capture: &str) {
        match capture {
            "indent" => self.indent = true,
            "indent.body" => self.body = true,
            "indent.operand" => self.operand = true,
            "outdent" => self.outdent = true,
            "keep" => self.keep = true,
            "verbatim" => self.verbatim = true,
            "shift" => self.shift = true,
            _ => {}
        }
    }
}

/// The indent captures of the layers of some lines.
pub struct Indents {
    /// Hosts before the regions in them.
    layers: Vec<LayerIndents>,
}

/// The captures of the indent query in one layer.
struct LayerIndents {
    tree: Tree,
    depth: usize,
    /// `None` for a language without an indent query.
    marks: Option<HashMap<usize, Marks>>,
}

impl Syntax {
    /// The indent captures for `lines` of `text`.
    pub fn indents(&self, text: &Rope, lines: Range<usize>) -> Indents {
        let byte = |line: usize| text.line_to_byte(line.min(text.len_lines()));
        let bytes = byte(lines.start)..byte(lines.end);
        let layers = (self.layers.iter())
            .filter(|l| l.config.ids[0] != MARKDOWN_INLINE && l.overlaps(&bytes))
            .map(|l| LayerIndents::new(l, l.tree.clone(), text, bytes.clone()));
        Indents {
            layers: layers.collect(),
        }
    }

    /// The indent captures of `line` as if `cs` had changed `old` into
    /// `new`, in the layer that holds char `pos` of `old`. The document and
    /// its trees do not change. `None` for a language without an indent
    /// query.
    pub fn probe(
        &self,
        cs: &ChangeSet,
        old: &Rope,
        new: &Rope,
        line: usize,
        pos: usize,
    ) -> Option<Indents> {
        let layer = self.layer_at(old, pos);
        layer.config.indents()?;
        let mut tree = layer.tree.clone();
        for edit in input_edits(cs, old) {
            tree.edit(&edit);
        }
        let mut parser = Parser::new();
        parser.set_language(&layer.config.language).ok()?;
        if layer.depth > 0 {
            parser.set_included_ranges(&tree.included_ranges()).ok()?;
        }
        let tree = parse_rope(&mut parser, new, Some(&tree))?;
        let bytes = new.line_to_byte(line)..new.line_to_byte((line + 1).min(new.len_lines()));
        Some(Indents {
            layers: vec![LayerIndents::new(layer, tree, new, bytes)],
        })
    }

    /// True if `line` is a later line of a statement at the top level of the
    /// language at char `pos`.
    pub fn continues_statement(&self, text: &Rope, line: usize, pos: usize) -> bool {
        let first = text.line_to_byte(line);
        let root = self.layer_at(text, pos).tree.root_node();
        let mut cursor = root.walk();
        root.children(&mut cursor)
            .any(|n| n.start_byte() < first && n.end_byte() > first)
    }
}

impl Indents {
    /// The indent of `line`. `None` for a blank line, and for a line in a
    /// syntax error: then the caller uses the bracket rules.
    pub fn hint(&self, text: &Rope, line: usize) -> Option<Hint> {
        let byte = first_token(text, line)?;
        let mut holders = self.layers.iter().filter(|l| l.contains(byte));
        let own = holders.next_back()?;
        // Hosts that answer, the nearest one first.
        let mut hosts = holders.rev().filter_map(|l| l.walk(byte, line));
        let inner = own.region_hint(text, byte, line);
        if hosts.clone().any(|h| h == Hint::Keep) {
            return Some(Hint::Keep);
        }
        inner.or_else(|| hosts.next())
    }

    /// As `hint`, for a new line that a probe made: also true if the line
    /// counts from another line of its own language.
    pub fn new_line(&self, text: &Rope, line: usize) -> Option<(bool, Hint)> {
        let byte = first_token(text, line)?;
        let own = self.layers.last()?;
        let raw = own.walk(byte, line)?;
        let anchored = matches!(
            raw,
            Hint::Level {
                anchor: Some(_),
                ..
            }
        );
        Some((anchored, own.region_hint(text, byte, line)?))
    }
}

/// The byte of the first char of `line` that is not a blank.
fn first_token(text: &Rope, line: usize) -> Option<usize> {
    let blanks = text
        .line(line)
        .chars()
        .take_while(|&c| c == ' ' || c == '\t')
        .count();
    let start = text.line_to_char(line) + blanks;
    let found = text.get_char(start).is_some_and(|c| !c.is_whitespace());
    found.then(|| text.char_to_byte(start))
}

impl LayerIndents {
    /// Run the indent query of `layer` on `bytes` of its tree `tree`.
    fn new(layer: &Layer, tree: Tree, text: &Rope, bytes: Range<usize>) -> Self {
        let marks = layer.config.indents().map(|query| {
            let mut cursor = QueryCursor::new();
            cursor.set_byte_range(bytes);
            let provider = |node: Node| {
                text.byte_slice(node.byte_range())
                    .chunks()
                    .map(str::as_bytes)
            };
            let mut marks: HashMap<usize, Marks> = HashMap::new();
            let mut matches = cursor.matches(query, tree.root_node(), provider);
            while let Some(m) = matches.next() {
                for c in m.captures() {
                    let name = query.capture_names()[c.index as usize];
                    marks.entry(c.node.id()).or_default().add(name);
                }
            }
            marks
        });
        LayerIndents {
            tree,
            depth: layer.depth,
            marks,
        }
    }

    fn contains(&self, byte: usize) -> bool {
        self.depth == 0
            || (self.tree.included_ranges().iter())
                .any(|r| r.start_byte <= byte && byte < r.end_byte)
    }

    /// The first line whose first token is in the region.
    fn first_line(&self, text: &Rope) -> Option<usize> {
        let start = self.tree.included_ranges().first()?.start_byte;
        (text.byte_to_line(start)..text.len_lines())
            .find(|&line| first_token(text, line).is_some_and(|b| b >= start))
    }

    /// The answer of this layer. In a region, the first line moves with the
    /// line before it, and the top level counts from the first line.
    fn region_hint(&self, text: &Rope, byte: usize, line: usize) -> Option<Hint> {
        let hint = self.walk(byte, line)?;
        if self.depth == 0 || hint == Hint::Keep {
            return Some(hint);
        }
        let first = self.first_line(text);
        if first == Some(line) {
            let before = (0..line).rev().find(|&l| first_token(text, l).is_some());
            return Some(before.map_or(Hint::Keep, |from| Hint::Shift { from }));
        }
        Some(match hint {
            Hint::Level {
                anchor: None,
                levels,
            } => Hint::Level {
                anchor: first,
                levels,
            },
            other => other,
        })
    }

    /// Walk up from the token at `byte`, the first of `line`.
    fn walk(&self, byte: usize, line: usize) -> Option<Hint> {
        let marks_of = self.marks.as_ref()?;
        let root = self.tree.root_node();
        let mut node = root.descendant_for_byte_range(byte, byte + 1);
        let mut outdent = false;
        let mut found = None;
        while let Some(n) = node {
            if n.is_error() || n.is_missing() {
                return None;
            }
            let marks = marks_of.get(&n.id()).copied().unwrap_or_default();
            if let Some(hint) = frozen(n, marks, byte) {
                return Some(hint);
            }
            outdent |= marks.outdent && n.start_byte() == byte;
            if found.is_none() && n.start_position().row < line {
                found = level_of(n, marks);
            }
            node = n.parent();
        }
        let (anchor, levels) = found.map_or((None, 0), |(row, levels)| (Some(row), levels));
        Some(Hint::Level {
            anchor,
            levels: if outdent { 0 } else { levels },
        })
    }
}

/// The anchor line and the levels that `n` gives the lines after its first
/// line. `None` for a node without an indent capture.
fn level_of(n: Node, marks: Marks) -> Option<(usize, usize)> {
    let row = n.start_position().row;
    if marks.body {
        let row = n.parent().map_or(row, |p| p.start_position().row);
        return Some((row, 1));
    }
    if marks.operand {
        return Some((row, usize::from(!starts_line(n))));
    }
    marks.indent.then_some((row, 1))
}

/// The answer for a line that starts inside a string or a comment.
fn frozen(n: Node, marks: Marks, byte: usize) -> Option<Hint> {
    let inside = n.start_byte() < byte;
    if marks.verbatim || (marks.keep && inside) {
        return Some(Hint::Keep);
    }
    let from = n.start_position().row;
    (marks.shift && inside).then_some(Hint::Shift { from })
}

/// True if only blanks are before `n` on its first line. The column of a
/// node counts bytes, and the nodes before it end before that column.
fn starts_line(n: Node) -> bool {
    let mut node = n;
    while let Some(parent) = node.parent() {
        if let Some(before) = node.prev_sibling() {
            return before.end_position().row < n.start_position().row;
        }
        node = parent;
    }
    true
}
