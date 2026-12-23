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

use std::collections::HashMap;
use std::ops::Range;

use ropey::Rope;
use tree_sitter::{Node, Parser, QueryCursor, StreamingIterator, Tree};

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

/// The captures of the indent query in one tree.
pub struct Indents {
    tree: Tree,
    marks: HashMap<usize, Marks>,
}

impl Syntax {
    /// The indent captures for `lines` of `text`. `None` for a language
    /// without an indent query.
    pub fn indents(&self, text: &Rope, lines: Range<usize>) -> Option<Indents> {
        self.indents_of(self.tree.clone(), text, lines)
    }

    /// The indent captures of `line` as if `cs` had changed `old` into
    /// `new`. The document and its tree do not change.
    pub fn probe(&self, cs: &ChangeSet, old: &Rope, new: &Rope, line: usize) -> Option<Indents> {
        self.config.indents()?;
        let mut tree = self.tree.clone();
        for edit in input_edits(cs, old) {
            tree.edit(&edit);
        }
        let mut parser = Parser::new();
        parser.set_language(&self.config.language).ok()?;
        let tree = parse_rope(&mut parser, new, Some(&tree))?;
        self.indents_of(tree, new, line..line + 1)
    }

    fn indents_of(&self, tree: Tree, text: &Rope, lines: Range<usize>) -> Option<Indents> {
        let query = self.config.indents()?;
        let byte = |line: usize| text.line_to_byte(line.min(text.len_lines()));
        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(byte(lines.start)..byte(lines.end));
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
        Some(Indents { tree, marks })
    }
}

impl Syntax {
    /// True if `line` is a later line of a statement at the top level.
    pub fn continues_statement(&self, text: &Rope, line: usize) -> bool {
        let first = text.line_to_byte(line);
        let root = self.tree.root_node();
        let mut cursor = root.walk();
        root.children(&mut cursor)
            .any(|n| n.start_byte() < first && n.end_byte() > first)
    }
}

impl Indents {
    /// The indent of `line`. `None` for a blank line, and for a line in a
    /// syntax error: then the caller uses the bracket rules.
    pub fn hint(&self, text: &Rope, line: usize) -> Option<Hint> {
        let blanks = text
            .line(line)
            .chars()
            .take_while(|&c| c == ' ' || c == '\t')
            .count();
        let start = text.line_to_char(line) + blanks;
        if text.get_char(start).is_none_or(char::is_whitespace) {
            return None;
        }
        self.walk(text.char_to_byte(start), line)
    }

    /// Walk up from the token at `byte`, the first of `line`.
    fn walk(&self, byte: usize, line: usize) -> Option<Hint> {
        let root = self.tree.root_node();
        let mut node = root.descendant_for_byte_range(byte, byte + 1);
        let mut outdent = false;
        let mut found = None;
        while let Some(n) = node {
            if n.is_error() || n.is_missing() {
                return None;
            }
            let marks = self.marks.get(&n.id()).copied().unwrap_or_default();
            if let Some(hint) = frozen(n, marks, byte) {
                return Some(hint);
            }
            outdent |= marks.outdent && n.start_byte() == byte;
            if found.is_none() && n.start_position().row < line {
                found = Self::level_of(n, marks);
            }
            node = n.parent();
        }
        let (anchor, levels) = found.map_or((None, 0), |(row, levels)| (Some(row), levels));
        Some(Hint::Level {
            anchor,
            levels: if outdent { 0 } else { levels },
        })
    }

    /// The anchor line and the levels that `n` gives the lines after its
    /// first line. `None` for a node without an indent capture.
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
