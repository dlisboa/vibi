//! The part of a long list that a popup shows. The menu, the picker and
//! the undo tree draw their rows with it.
//!
//! ```text
//! ╭────────────╮
//! │ delta      │   scroll = 3: the row of index 3 is the first
//! │ epsilon   ▐│
//! │ zeta      ▐│   ▐ = the scrollbar, only if the list does not fit
//! ╰────────────╯
//! ```

use super::surface::Surface;
use super::theme::Theme;
use crate::core::rect::Rect;

/// The rows of a list that are on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisibleRows {
    /// The cells of the rows, without the scrollbar.
    pub rect: Rect,
    /// The index of the first row on the screen.
    pub scroll: usize,
    /// The cells of the rows and the scrollbar.
    area: Rect,
    /// The number of rows in the list.
    total: usize,
}

impl VisibleRows {
    /// The rows of a list of `total` rows that `area` shows. The first one
    /// is `scroll`, or the nearest row that keeps `selected` in view.
    pub fn new(area: Rect, total: usize, scroll: usize, selected: usize) -> Self {
        let height = usize::from(area.h);
        let has_bar = total > height && area.w > 2;
        Self {
            rect: Rect::new(area.x, area.y, area.w - u16::from(has_bar), area.h),
            scroll: keep_visible(scroll, selected, total, height),
            area,
            total,
        }
    }

    /// The index and the cells of each row, from the top down.
    pub fn iter(&self) -> impl Iterator<Item = (usize, Rect)> {
        let Rect { x, w, .. } = self.rect;
        (self.scroll..self.total)
            .zip(self.rect.y..self.rect.bottom())
            .map(move |(index, y)| (index, Rect::new(x, y, w, 1)))
    }

    /// Draw the thumb of the scrollbar (`▐`) in the last column. Does
    /// nothing if the list fits.
    pub fn draw_scrollbar(&self, surface: &mut Surface, theme: &Theme) {
        if self.rect.w == self.area.w {
            return;
        }
        let vis = usize::from(self.area.h);
        let thumb = (vis * vis / self.total).max(1).min(vis);
        let top = self.scroll * (vis - thumb) / (self.total - vis);
        let bar = Rect::new(self.rect.right(), self.area.y, 1, self.area.h);
        for y in (bar.y..bar.bottom()).skip(top).take(thumb) {
            surface.set_str(bar.x, y, "▐", theme.popup_border, bar.right());
        }
    }
}

/// The scroll nearest to `scroll` that has the row `selected` in the
/// `height` visible rows, with no empty rows after a long list.
fn keep_visible(scroll: usize, selected: usize, total: usize, height: usize) -> usize {
    let scroll = scroll.min(total.saturating_sub(height));
    if selected < scroll {
        selected
    } else if selected >= scroll + height {
        selected + 1 - height
    } else {
        scroll
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The visible indices of a list of `total` rows, 3 rows high.
    fn indices(total: usize, scroll: usize, selected: usize) -> Vec<usize> {
        let area = Rect::new(0, 0, 10, 3);
        VisibleRows::new(area, total, scroll, selected)
            .iter()
            .map(|(index, _)| index)
            .collect()
    }

    #[test]
    fn the_selected_row_stays_in_view() {
        assert_eq!(indices(2, 0, 1), [0, 1]);
        assert_eq!(indices(9, 0, 5), [3, 4, 5]);
        assert_eq!(indices(9, 4, 5), [4, 5, 6]);
        assert_eq!(indices(9, 4, 2), [2, 3, 4]);
    }

    #[test]
    fn a_long_list_fills_the_area() {
        assert_eq!(indices(5, 4, 4), [2, 3, 4]);
    }

    #[test]
    fn only_a_long_list_has_a_scrollbar() {
        let area = Rect::new(2, 1, 10, 3);
        let rows = VisibleRows::new(area, 3, 0, 0);
        assert_eq!(rows.rect, area);
        let rows = VisibleRows::new(area, 4, 0, 0);
        assert_eq!(rows.rect, Rect::new(2, 1, 9, 3));
        assert_eq!(rows.iter().last(), Some((2, Rect::new(2, 3, 9, 1))));
    }
}
