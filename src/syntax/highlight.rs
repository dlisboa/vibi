//! The highlight spans of all layers, in paint order.

use std::ops::Range;

use ropey::Rope;
use tree_sitter::{Node, QueryCursor, StreamingIterator};

use super::Highlight;
use super::layers::Layer;

/// One capture found by a query, in bytes.
struct Found {
    start: usize,
    end: usize,
    depth: usize,
    pattern: usize,
    scope: &'static str,
}

/// The highlights of `layers` on `lines`. See `Syntax::highlights`.
pub(super) fn highlights(layers: &[Layer], text: &Rope, lines: Range<usize>) -> Vec<Highlight> {
    let last = text.len_lines();
    let start = text.line_to_byte(lines.start.min(last));
    let end = text.line_to_byte(lines.end.min(last));
    let mut found = Vec::new();
    for layer in layers {
        collect(layer, text, start..end, &mut found);
    }
    let mut found = cut_host_strings(layers, found);
    found.sort_by_key(|f| {
        (
            f.depth,
            std::cmp::Reverse(f.end - f.start),
            std::cmp::Reverse(f.pattern),
        )
    });
    found
        .into_iter()
        .map(|f| Highlight {
            start: text.byte_to_char(f.start),
            end: text.byte_to_char(f.end),
            scope: f.scope,
        })
        .collect()
}

/// A string color of a host does not paint inside a region that another
/// grammar reads: the names that the inner query leaves plain are not a
/// string (SQL in a Go string, a fence in Markdown).
fn cut_host_strings(layers: &[Layer], found: Vec<Found>) -> Vec<Found> {
    let inner: Vec<(usize, tree_sitter::Range)> = (layers.iter().filter(|l| l.depth > 0))
        .flat_map(|l| l.tree.included_ranges().into_iter().map(|r| (l.depth, r)))
        .collect();
    let mut out = Vec::with_capacity(found.len());
    for mut f in found {
        if !(f.scope.starts_with("string") || f.scope == "markup.raw") {
            out.push(f);
            continue;
        }
        for (_, r) in inner.iter().filter(|(depth, _)| *depth > f.depth) {
            if r.start_byte < f.end && f.start < r.end_byte {
                if f.start < r.start_byte {
                    out.push(Found {
                        end: r.start_byte,
                        ..f
                    });
                }
                f.start = r.end_byte.min(f.end);
            }
        }
        if f.start < f.end {
            out.push(f);
        }
    }
    out
}

/// Add the captures of `layer` in `bytes` to `out`. A child layer paints
/// only inside its included ranges.
fn collect(layer: &Layer, text: &Rope, bytes: Range<usize>, out: &mut Vec<Found>) {
    let included = (layer.depth > 0).then(|| layer.tree.included_ranges());
    let hidden = |r: &tree_sitter::Range| r.end_byte <= bytes.start || bytes.end <= r.start_byte;
    if included.as_ref().is_some_and(|r| r.iter().all(hidden)) {
        return;
    }
    let Some(query) = layer.config.query() else {
        return;
    };
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(bytes);
    let provider = |node: Node| {
        text.byte_slice(node.byte_range())
            .chunks()
            .map(str::as_bytes)
    };
    let mut matches = cursor.matches(query, layer.tree.root_node(), provider);
    while let Some(m) = matches.next() {
        for c in m.captures() {
            let name = query.capture_names()[c.index as usize];
            if !is_hint(name) {
                let found = Found {
                    start: c.node.start_byte(),
                    end: c.node.end_byte(),
                    depth: layer.depth,
                    pattern: m.pattern_index,
                    scope: canonical_scope(name),
                };
                push_clipped(found, included.as_deref(), out);
            }
        }
    }
}

/// Add `found`, cut to the `included` ranges of its layer.
fn push_clipped(found: Found, included: Option<&[tree_sitter::Range]>, out: &mut Vec<Found>) {
    let Some(ranges) = included else {
        return out.push(found);
    };
    out.extend(ranges.iter().filter_map(|r| {
        let start = found.start.max(r.start_byte);
        let end = found.end.min(r.end_byte);
        (start < end).then_some(Found {
            start,
            end,
            ..found
        })
    }));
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
