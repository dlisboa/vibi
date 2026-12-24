//! The grid of the command-line completion, above the command line.
//!
//! ```text
//! ╭─ commands 2/7 ─────────────────────────────────────────╮
//! │ last-substitute   lsp-restart   lsp-stop               │
//! │ lsp-log           ls                                   │
//! │ Open the log (stderr) of the language server of this…  │
//! ╰────────────────────────────────────────────────────────╯
//! :lsp-log
//! ```
//!
//! The matches fill the columns from the top down, as in the prompt of
//! Helix (`core::grid::Grid`). The selected match has the selection style,
//! and the part that the user typed is bold. The last row of the box shows
//! the documentation of the selected match, if the matches have any. With
//! more columns than fit, the grid shows one page, and the title says
//! which.

use unicode_width::UnicodeWidthStr;

use super::popup::{Anchor, draw_box, place};
use super::surface::Surface;
use super::theme::Theme;
use crate::core::grid::Grid;
use crate::core::rect::Rect;
use crate::editor::message::Completion;

/// The widest box that the documentation makes, in cells.
const MAX_DOC: usize = 70;

/// Draw the grid for `comp`.
pub fn draw(surface: &mut Surface, comp: &Completion, theme: &Theme) {
    if comp.items.is_empty() {
        return;
    }
    let screen = surface.area;
    let grid = comp.grid(screen.w, screen.h);
    let docs = comp.items.iter().any(|i| i.doc.is_some());
    let title = title_text(comp, &grid);
    let content_w = grid
        .widest_page()
        .max(title.width() + 4)
        .max(doc_width(comp));
    let w = u16::try_from(content_w + 2).unwrap_or(u16::MAX);
    let h = u16::try_from(grid.rows + usize::from(docs) + 2).unwrap_or(u16::MAX);
    let rect = place(Anchor::AboveCmdline, w, h, screen);
    let inner = draw_box(surface, rect, &title, theme.popup_border, theme.popup);
    if inner.is_empty() {
        return;
    }
    draw_cells(surface, inner, comp, &grid, theme);
    if docs {
        draw_doc(surface, inner, comp, theme);
    }
}

/// The width that the longest documentation needs, with its padding, up to
/// `MAX_DOC` cells. The box has this width for all matches, so it does not
/// change size when the selection moves.
fn doc_width(comp: &Completion) -> usize {
    let longest = comp
        .items
        .iter()
        .filter_map(|i| i.doc.as_deref())
        .map(|d| d.lines().next().unwrap_or("").width())
        .max()
        .unwrap_or(0);
    if longest == 0 {
        0
    } else {
        (longest + 2).min(MAX_DOC)
    }
}

/// `commands 3/12`, and `· page 2/4` when there is more than one page.
fn title_text(comp: &Completion, grid: &Grid) -> String {
    let base = format!("{} {}/{}", comp.title, comp.index + 1, comp.items.len());
    if grid.pages() > 1 {
        let page = grid.page_of(comp.index) + 1;
        format!("{base} · page {page}/{}", grid.pages())
    } else {
        base
    }
}

/// The cells of the page that has the selected match.
fn draw_cells(surface: &mut Surface, inner: Rect, comp: &Completion, grid: &Grid, theme: &Theme) {
    let mut x = inner.x;
    for col in grid.page_cols(grid.page_of(comp.index)) {
        let width = u16::try_from(grid.col_w[col]).unwrap_or(0);
        for row in 0..grid.rows {
            let Some(index) = grid.index(col, row) else {
                continue;
            };
            let y = inner.y.saturating_add(u16::try_from(row).unwrap_or(0));
            draw_cell(
                surface,
                Rect::new(x, y, width, 1),
                inner.right(),
                comp,
                index,
                theme,
            );
        }
        x = x.saturating_add(width);
    }
}

/// One cell: a space, the label with its typed part in bold, a space.
fn draw_cell(
    surface: &mut Surface,
    cell: Rect,
    right: u16,
    comp: &Completion,
    index: usize,
    theme: &Theme,
) {
    let style = theme.popup_row(index == comp.index);
    let clip = Rect::new(cell.x, cell.y, cell.w.min(right.saturating_sub(cell.x)), 1);
    surface.fill(clip, style);
    let label = cut(&comp.items[index].text, Completion::MAX_LABEL);
    let typed = comp.typed.chars().count();
    let (head, tail) = split_chars(&label, typed);
    let head = if label.starts_with(&comp.typed) {
        head
    } else {
        ""
    };
    let tail = if head.is_empty() {
        label.as_str()
    } else {
        tail
    };
    let x = cell.x.saturating_add(1);
    surface.set_str(x, cell.y, head, style.bold(), clip.right());
    let after = x.saturating_add(u16::try_from(head.width()).unwrap_or(0));
    surface.set_str(after, cell.y, tail, style, clip.right());
}

/// The documentation of the selected match, on the last row.
fn draw_doc(surface: &mut Surface, inner: Rect, comp: &Completion, theme: &Theme) {
    let Some(doc) = comp.items[comp.index].doc.as_deref() else {
        return;
    };
    let y = inner.bottom().saturating_sub(1);
    let style = theme.popup.patch(theme.text_inactive);
    let text = cut(
        doc.lines().next().unwrap_or(""),
        usize::from(inner.w).saturating_sub(2),
    );
    surface.set_str(inner.x.saturating_add(1), y, &text, style, inner.right());
}

/// `text`, or its start and a `…` if it is longer than `max` chars.
fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let keep: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{keep}…")
}

/// `text` split after `n` chars.
fn split_chars(text: &str, n: usize) -> (&str, &str) {
    let at = text.char_indices().nth(n).map_or(text.len(), |(i, _)| i);
    text.split_at(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_and_split() {
        assert_eq!(cut("short", 10), "short");
        assert_eq!(cut("a-long-name", 6), "a-lon…");
        assert_eq!(cut("anything", 0), "…");
        assert_eq!(split_chars("lsp-log", 3), ("lsp", "-log"));
        assert_eq!(split_chars("ab", 5), ("ab", ""));
        assert_eq!(split_chars("é-é", 1), ("é", "-é"));
    }
}
