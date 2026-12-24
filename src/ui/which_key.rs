//! The which-key popup: the keys that can follow the pending keys.
//!
//! The app opens it when `Pending` waits and no key arrives within
//! `Options::which_key_delay_ms`. It shows a title (the group label, for
//! example "goto") and one entry per next key, in columns: the key, then
//! the doc of its action or `+label` for a group. When all entries fit in
//! one column, the column can be as wide as the screen; else each column
//! is at most `MAX_COLUMN` cells. Any key closes it and then runs as usual.

use super::compositor::{Component, EventResult};
use super::popup::{Anchor, draw_box, place};
use super::surface::Surface;
use crate::core::rect::Rect;
use crate::editor::Editor;
use crate::input::key::KeyEvent;

/// The widest a column gets when there are multiple columns.
const MAX_COLUMN: usize = 36;

/// The narrowest a column gets when splitting into multiple columns.
const MIN_COLUMN: usize = 24;

/// The which-key popup.
#[derive(Debug, Clone)]
pub struct WhichKey {
    /// The title.
    pub title: String,
    /// The entries: the key in notation, and its description.
    pub entries: Vec<(String, String)>,
}

impl WhichKey {
    /// The width of the key part of each entry.
    fn key_width(&self) -> usize {
        longest(self.entries.iter().map(|(key, _)| key))
    }

    /// The column width, the number of columns and rows for a screen.
    fn grid(&self, screen: Rect) -> (usize, usize, usize) {
        let key_w = self.key_width();
        let doc_w = longest(self.entries.iter().map(|(_, doc)| doc));
        let usable_w = usize::from(screen.w.saturating_sub(4)).max(1);
        let max_rows = usize::from(screen.h.saturating_sub(4)).max(1);
        let needed_cols = self.entries.len().div_ceil(max_rows).max(1);
        let max_cols = (usable_w / (MIN_COLUMN + 2)).max(1);
        let cols = needed_cols.min(max_cols);
        let cap = if cols == 1 {
            usable_w
        } else {
            (usable_w / cols).saturating_sub(2).min(MAX_COLUMN)
        };
        let col_w = (key_w + 2 + doc_w).min(cap).max(1);
        let rows = self.entries.len().div_ceil(cols).min(max_rows);
        (col_w, cols, rows)
    }
}

/// The length of the longest text in chars. 1 if there are no texts.
fn longest<'a>(texts: impl Iterator<Item = &'a String>) -> usize {
    texts.map(|t| t.chars().count()).max().unwrap_or(1)
}

impl Component for WhichKey {
    fn render(&self, screen: Rect, surface: &mut Surface, editor: &Editor) {
        let theme = &editor.config.theme;
        let (col_w, cols, rows) = self.grid(screen);
        let title_w = self.title.chars().count() + 6;
        let w = u16::try_from((cols * (col_w + 2) + 2).max(title_w)).unwrap_or(screen.w);
        let h = u16::try_from(rows + 2).unwrap_or(screen.h);
        let rect = place(Anchor::BottomRight, w, h, screen);
        let inner = draw_box(surface, rect, &self.title, theme.popup_border, theme.popup);
        let key_w = self.key_width();
        for (i, (key, doc)) in self.entries.iter().enumerate().take(cols * rows) {
            let (col, row) = (i / rows, i % rows);
            let x = inner.x + u16::try_from(col * (col_w + 2) + 1).unwrap_or(0);
            let y = inner.y + u16::try_from(row).unwrap_or(0);
            // On a low screen, the box can have fewer rows than `grid` asks
            // for, or only its border.
            if y >= inner.bottom() {
                continue;
            }
            let end = x
                .saturating_add(u16::try_from(col_w).unwrap_or(0))
                .min(inner.right());
            let after_key = surface.set_str(x, y, key, theme.which_key_key, end);
            let pad = u16::try_from(key_w - key.chars().count() + 2).unwrap_or(2);
            surface.set_str(after_key + pad, y, doc, theme.popup, end);
        }
    }

    fn handle_key(&mut self, _key: KeyEvent, _editor: &mut Editor) -> EventResult {
        EventResult::Close { pass_on: true }
    }

    fn name(&self) -> &'static str {
        "which-key"
    }
}
