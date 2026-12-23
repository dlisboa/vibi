//! Syntax text objects (`af`, `ic`, `aa` …), the syntax ladder for
//! `<C-9>`, and the function and class motions.
//!
//! The objects come from the text object query of the language
//! (`queries/<lang>.scm`): `@function.outer`, `@function.inner`,
//! `@class.outer`, `@class.inner`, `@parameter.inner`, `@comment.outer`.
//! Two objects have no capture and are computed:
//!
//! - an inner object that is a `{ }` block loses its braces (`dif` keeps
//!   `{}`); a missing inner capture is the outer node;
//! - `aa` is the parameter with the comma and blanks after it, or, for
//!   the last parameter, before it: `fn f(a, b)`, `daa` on `b` gives
//!   `fn f(a)`.

use std::ops::Range;

use ropey::Rope;
use tree_sitter::{Node, QueryCursor, StreamingIterator};

use super::Syntax;
use super::layers::Layer;
use crate::core::chars::is_blank;
use crate::core::textobject::SyntaxObject;
use crate::core::widen::SelectionLadder;

/// The char range of `node`.
fn chars(text: &Rope, node: Node) -> (usize, usize) {
    let r = node.byte_range();
    (text.byte_to_char(r.start), text.byte_to_char(r.end))
}

/// The ranges of capture `name` in all layers, in chars.
fn captures(syntax: &Syntax, text: &Rope, name: &str) -> Vec<(usize, usize)> {
    (syntax.layers.iter())
        .flat_map(|layer| layer_captures(layer, text, name))
        .collect()
}

/// The ranges of capture `name` in one layer.
fn layer_captures(layer: &Layer, text: &Rope, name: &str) -> Vec<(usize, usize)> {
    let Some(query) = layer.config.objects() else {
        return Vec::new();
    };
    let Some(index) = query.capture_index_for_name(name) else {
        return Vec::new();
    };
    let mut cursor = QueryCursor::new();
    let provider = |node: Node| {
        text.byte_slice(node.byte_range())
            .chunks()
            .map(str::as_bytes)
    };
    let mut matches = cursor.matches(query, layer.tree.root_node(), provider);
    let mut out = Vec::new();
    while let Some(m) = matches.next() {
        out.extend(
            m.captures()
                .iter()
                .filter(|c| c.index == index)
                .map(|c| chars(text, c.node)),
        );
    }
    out
}

/// The innermost range of capture `name` that contains `pos`.
fn innermost(syntax: &Syntax, text: &Rope, name: &str, pos: usize) -> Option<(usize, usize)> {
    let containing = captures(syntax, text, name)
        .into_iter()
        .filter(|&(s, e)| s <= pos && pos < e.max(s + 1));
    containing.min_by_key(|&(s, e)| e - s)
}

/// The range of `object` at `pos`, inner or around.
pub fn select(
    syntax: &Syntax,
    text: &Rope,
    pos: usize,
    object: SyntaxObject,
    inner: bool,
) -> Option<(usize, usize)> {
    let name = object.capture();
    if object == SyntaxObject::Parameter {
        let param = innermost(syntax, text, "parameter.inner", pos)?;
        return Some(if inner {
            param
        } else {
            with_comma(text, param)
        });
    }
    let outer = innermost(syntax, text, &format!("{name}.outer"), pos)?;
    if !inner {
        return Some(outer);
    }
    let body = captures(syntax, text, &format!("{name}.inner"))
        .into_iter()
        .filter(|&(s, e)| outer.0 <= s && e <= outer.1)
        .max_by_key(|&(s, e)| e - s)
        .unwrap_or(outer);
    Some(without_braces(text, body))
}

/// A `{ … }` range without its braces.
fn without_braces(text: &Rope, (s, e): (usize, usize)) -> (usize, usize) {
    let braced = e > s + 1 && text.char(s) == '{' && text.char(e - 1) == '}';
    if braced { (s + 1, e - 1) } else { (s, e) }
}

/// A parameter with the `,` and blanks after it, or else the `,` and
/// blanks before it.
fn with_comma(text: &Rope, (s, e): (usize, usize)) -> (usize, usize) {
    let blank = |i: usize| text.get_char(i).is_some_and(is_blank);
    if text.get_char(e) == Some(',') {
        let mut end = e + 1;
        while blank(end) {
            end += 1;
        }
        return (s, end);
    }
    let mut start = s;
    while start > 0 && blank(start - 1) {
        start -= 1;
    }
    if start > 0 && text.char(start - 1) == ',' {
        (start - 1, e)
    } else {
        (s, e)
    }
}

/// All start positions of `object` in the document, in order.
pub fn all_starts(syntax: &Syntax, text: &Rope, object: SyntaxObject) -> Vec<usize> {
    let mut starts: Vec<usize> = captures(syntax, text, &format!("{}.outer", object.capture()))
        .into_iter()
        .map(|(s, _)| s)
        .collect();
    starts.sort_unstable();
    starts.dedup();
    starts
}

/// The start of the next (`forward`) or previous `object` from `pos`.
pub fn next_start(
    syntax: &Syntax,
    text: &Rope,
    object: SyntaxObject,
    pos: usize,
    forward: bool,
) -> Option<usize> {
    let starts = captures(syntax, text, &format!("{}.outer", object.capture()))
        .into_iter()
        .map(|(s, _)| s);
    if forward {
        starts.filter(|&s| s > pos).min()
    } else {
        starts.filter(|&s| s < pos).max()
    }
}

/// The ladder of `<C-9>` on syntax nodes: the smallest named node that
/// strictly contains the range.
#[derive(Debug, Clone, Copy)]
pub struct SyntaxLadder<'a>(pub &'a Syntax);

impl SelectionLadder for SyntaxLadder<'_> {
    fn expand(&self, text: &Rope, range: (usize, usize)) -> Option<(usize, usize)> {
        let (start, end) = (text.char_to_byte(range.0), text.char_to_byte(range.1));
        // The smallest larger node of any layer that holds the range: a
        // node of the script first, then the nodes of the page around it.
        (self.0.layers.iter())
            .filter(|l| l.contains(start))
            .filter_map(|l| larger_node(l, start, end))
            .min_by_key(Range::len)
            .map(|r| (text.byte_to_char(r.start), text.byte_to_char(r.end)))
    }
}

/// The smallest named node of `layer` that strictly contains the bytes.
fn larger_node(layer: &Layer, start: usize, end: usize) -> Option<Range<usize>> {
    let root = layer.tree.root_node();
    let mut node = root.named_descendant_for_byte_range(start, end)?;
    loop {
        let r = node.byte_range();
        if r.start <= start && end <= r.end && r.end - r.start > end - start {
            return Some(r);
        }
        node = node.parent()?;
    }
}
