//! Find the embedded regions of a layer with its injections query.
//!
//! The query follows the tree-sitter convention:
//!
//! - `@injection.content` marks the text of the embedded language;
//! - `(#set! injection.language "css")` or an `@injection.language`
//!   capture (a fence info string, a template tag) names the language;
//! - `injection.include-children` keeps the named children of the content
//!   node. Without it they are cut out (a `> ` prefix in a quoted fence);
//! - `injection.combined` makes one region of the contents that have the
//!   same parent node (the parts of one template literal).
//!
//! A language without a grammar gives no region.

use ropey::Rope;
use tree_sitter::{Node, Query, QueryCursor, QueryMatch, Range, StreamingIterator};

use super::languages::{LanguageConfig, for_injection};
use super::layers::Layer;

/// One embedded region and its grammar.
pub(super) struct Region {
    /// The grammar of the region.
    pub config: &'static LanguageConfig,
    /// The included ranges, in text order, none empty.
    pub ranges: Vec<Range>,
}

/// The settings of one match.
struct Found<'tree> {
    config: &'static LanguageConfig,
    content: Node<'tree>,
    include_children: bool,
    combined: bool,
}

/// The regions that one layer gives, with those that can still grow.
#[derive(Default)]
struct Regions {
    all: Vec<Region>,
    /// The combined regions, by (pattern, parent node): their index.
    open: Vec<((usize, usize), usize)>,
}

impl Regions {
    /// Add `ranges` as a region, or to the combined region of `key`.
    fn add(&mut self, key: (usize, usize), found: &Found, ranges: Vec<Range>) {
        if found.combined {
            if let Some(&(_, i)) = self.open.iter().find(|(k, _)| *k == key) {
                return self.all[i].ranges.extend(ranges);
            }
            self.open.push((key, self.all.len()));
        }
        self.all.push(Region {
            config: found.config,
            ranges,
        });
    }
}

/// The regions of `layer`, in text order.
pub(super) fn regions(layer: &Layer, text: &Rope) -> Vec<Region> {
    let Some(query) = layer.config.injections() else {
        return Vec::new();
    };
    let parent = (layer.depth > 0).then(|| layer.tree.included_ranges());
    let mut cursor = QueryCursor::new();
    let provider = |node: Node| {
        text.byte_slice(node.byte_range())
            .chunks()
            .map(str::as_bytes)
    };
    let mut matches = cursor.matches(query, layer.tree.root_node(), provider);
    let mut out = Regions::default();
    while let Some(m) = matches.next() {
        let Some(found) = read(query, m, text) else {
            continue;
        };
        let mut ranges = content_ranges(found.content, found.include_children);
        if let Some(parent) = &parent {
            ranges = intersect(&ranges, parent);
        }
        if ranges.is_empty() {
            continue;
        }
        let parent_node = found.content.parent().map_or(0, |p| p.id());
        out.add((m.pattern_index, parent_node), &found, ranges);
    }
    out.all
}

/// The grammar, the content node and the flags of match `m`.
fn read<'tree>(query: &Query, m: &QueryMatch<'_, 'tree>, text: &Rope) -> Option<Found<'tree>> {
    let capture = |name: &str| {
        let index = query.capture_index_for_name(name)?;
        m.captures().iter().find(|c| c.index == index)
    };
    let content = capture("injection.content")?.node;
    let settings = query.property_settings(m.pattern_index);
    let setting = |key: &str| settings.iter().find(|p| &*p.key == key);
    let name = match setting("injection.language").and_then(|p| p.value.as_deref()) {
        Some(name) => name.to_string(),
        None => text
            .byte_slice(capture("injection.language")?.node.byte_range())
            .to_string(),
    };
    Some(Found {
        config: for_injection(name.trim())?,
        content,
        include_children: setting("injection.include-children").is_some(),
        combined: setting("injection.combined").is_some(),
    })
}

/// The range of `node`, without the ranges of its named children unless
/// `include_children`.
fn content_ranges(node: Node, include_children: bool) -> Vec<Range> {
    let mut out = Vec::new();
    let mut rest = node.range();
    if !include_children {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            let hole = child.range();
            out.push(Range {
                end_byte: hole.start_byte,
                end_point: hole.start_point,
                ..rest
            });
            rest.start_byte = hole.end_byte;
            rest.start_point = hole.end_point;
        }
    }
    out.push(rest);
    out.retain(|r| r.start_byte < r.end_byte);
    out
}

/// The parts of `ranges` that are inside `parent`. Both are in text order.
fn intersect(ranges: &[Range], parent: &[Range]) -> Vec<Range> {
    let mut out = Vec::new();
    for r in ranges {
        for p in parent {
            let mut part = *r;
            if p.start_byte > part.start_byte {
                part.start_byte = p.start_byte;
                part.start_point = p.start_point;
            }
            if p.end_byte < part.end_byte {
                part.end_byte = p.end_byte;
                part.end_point = p.end_point;
            }
            if part.start_byte < part.end_byte {
                out.push(part);
            }
        }
    }
    out
}
