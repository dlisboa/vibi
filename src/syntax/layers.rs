//! The layers of a syntax tree. Layer 0 is the tree of the document's
//! language. Each other layer is the tree of an embedded language: a
//! `<script>` body, a Markdown fence, a SQL string.
//!
//! ```text
//! tree of layer 0 ──injections query──▶ regions ──▶ layers of depth 1
//! tree of depth 1 ──injections query──▶ regions ──▶ layers of depth 2 …
//! ```
//!
//! The list is in breadth-first order, so a layer comes after its parent.
//! A child parser reads the whole rope but sees only the included ranges
//! of its region, so its byte offsets are those of the whole text.
//!
//! After an edit, each region takes the old tree of the same grammar at
//! the same start. A region that no edit touches keeps it as it is; the
//! others parse again from it.

use std::collections::HashMap;

use ropey::Rope;
use tree_sitter::{Parser, Range, Tree};

use super::injections::{self, Region};
use super::languages::{LanguageConfig, MARKDOWN_INLINE};
use super::parse_rope;

/// The deepest injection: Markdown → HTML → JavaScript → a tagged
/// template → one more.
const MAX_DEPTH: usize = 4;

/// The largest text that gets injected layers (512 KB). The injections
/// query reads the whole tree after each edit.
pub const MAX_INJECTED_BYTES: usize = 512 << 10;

/// The tree of one language in one part of the text. A clone shares the
/// nodes of the tree, so it is cheap.
#[derive(Clone)]
pub(super) struct Layer {
    /// The grammar and its queries.
    pub config: &'static LanguageConfig,
    /// 0 for the document's language, parents before children.
    pub depth: usize,
    /// The tree. Its included ranges are the region of the layer.
    pub tree: Tree,
}

impl Layer {
    /// True for the text inside a Markdown block. It is a layer of its own,
    /// but for the user it is a part of Markdown.
    pub fn is_markdown_inline(&self) -> bool {
        self.config.id() == MARKDOWN_INLINE
    }

    /// True if a part of the layer's region is in `bytes`.
    pub fn overlaps(&self, bytes: &std::ops::Range<usize>) -> bool {
        self.depth == 0
            || (self.tree.included_ranges().iter())
                .any(|r| r.start_byte < bytes.end && bytes.start < r.end_byte)
    }

    /// True if byte `byte` is in the region of the layer.
    pub fn contains(&self, byte: usize) -> bool {
        self.depth == 0
            || (self.tree.included_ranges().iter())
                .any(|r| r.start_byte <= byte && byte < r.end_byte)
    }
}

/// The old child layers, by grammar and start byte.
type Old = HashMap<(&'static str, usize), Layer>;

/// Replace the child layers of `layers` (the root is first) by those of
/// the current root tree. `changed` holds the byte spans of the new text
/// that the last edit wrote.
pub(super) fn rebuild(
    layers: &mut Vec<Layer>,
    parser: &mut Parser,
    text: &Rope,
    changed: &[(usize, usize)],
) {
    let mut old: Old = layers
        .split_off(1)
        .into_iter()
        .filter_map(|l| {
            let start = l.tree.included_ranges().first()?.start_byte;
            Some(((l.config.id(), start), l))
        })
        .collect();
    if text.len_bytes() > MAX_INJECTED_BYTES {
        return;
    }
    let mut parent = 0;
    while parent < layers.len() {
        let depth = layers[parent].depth + 1;
        if depth <= MAX_DEPTH {
            for region in injections::regions(&layers[parent], text) {
                let start = region.ranges[0].start_byte;
                let before = old.remove(&(region.config.id(), start));
                layers.extend(parse(parser, text, &region, depth, before, changed));
            }
        }
        parent += 1;
    }
}

/// The layer of `region`: `before` if no edit touched it, else a parse
/// that starts from `before`.
fn parse(
    parser: &mut Parser,
    text: &Rope,
    region: &Region,
    depth: usize,
    before: Option<Layer>,
    changed: &[(usize, usize)],
) -> Option<Layer> {
    if let Some(layer) = &before
        && layer.tree.included_ranges() == region.ranges
        && !touched(&region.ranges, changed)
    {
        return before.map(|l| Layer { depth, ..l });
    }
    parser.set_language(&region.config.language).ok()?;
    parser.set_included_ranges(&region.ranges).ok()?;
    // The inline grammar of Markdown gives wrong trees from an old tree.
    // Its regions are small (one paragraph), so parse them from nothing.
    let old = before.as_ref().filter(|l| !l.is_markdown_inline());
    let tree = parse_rope(parser, text, old.map(|l| &l.tree))?;
    Some(Layer {
        config: region.config,
        depth,
        tree,
    })
}

/// True if a changed span overlaps or touches the span of `ranges`, the
/// gaps between them included.
fn touched(ranges: &[Range], changed: &[(usize, usize)]) -> bool {
    let (Some(first), Some(last)) = (ranges.first(), ranges.last()) else {
        return true;
    };
    changed
        .iter()
        .any(|&(start, end)| start <= last.end_byte && end >= first.start_byte)
}
