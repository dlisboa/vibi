//! The styles of the syntax highlights. The editor view, the preview of
//! the picker and the code blocks of Markdown use them.

use std::ops::Range;

use ropey::Rope;

use super::style::Style;
use super::theme::Theme;
use crate::syntax::Syntax;

/// A range of chars and its style: `(start, end, style)`.
pub type StyledRange = (usize, usize, Style);

/// The highlights of `lines` in paint order, each with the theme style of
/// its scope. A text without a `syntax` has none.
pub fn styled_ranges(
    syntax: Option<&Syntax>,
    text: &Rope,
    lines: Range<usize>,
    theme: &Theme,
) -> Vec<StyledRange> {
    let Some(syntax) = syntax else {
        return Vec::new();
    };
    syntax
        .highlights(text, lines)
        .into_iter()
        .map(|h| (h.start, h.end, theme.get(h.scope)))
        .collect()
}

/// The style of the char at `pos`. A later range is on top of an earlier
/// one.
pub fn style_at(ranges: &[StyledRange], pos: usize) -> Style {
    ranges
        .iter()
        .rev()
        .find(|&&(start, end, _)| (start..end).contains(&pos))
        .map_or(Style::new(), |&(_, _, style)| style)
}
