//! The start screen shown when vibi starts with no file.
//!
//! Draws a centered title and a few key hints using the
//! terminal's own background (`Theme::text`). It is drawn over the empty buffer, which keeps its
//! line number and `~` rows. It stays while the user types a `:` command, and goes on the first edit.

use super::style::Style;
use super::surface::Surface;
use crate::core::rect::Rect;
use crate::editor::Editor;

/// Key hints shown on the start screen.
const HINTS: [(&str, &str); 4] = [
    ("<Space>f", "Find files"),
    ("<Space>/", "Search across files"),
    (":help   ", "Open documentation"),
    (":q      ", "Quit vibi"),
];

/// Draw the centered start screen inside `area` (above the status line).
pub fn render(editor: &Editor, area: Rect, surface: &mut Surface) {
    let theme = &editor.config.theme;
    let title = format!("vibi {}", crate::VERSION);
    let total_h = u16::try_from(2 + HINTS.len()).unwrap_or(area.h);
    let mut y = area.y + area.h.saturating_sub(total_h) / 2;

    let heading = theme.get("markup.heading").bold();
    let key_style = theme.which_key_key.only_fg().bold();

    draw_centered(surface, area, y, &title, heading);
    y = y.saturating_add(2);

    // Center the hint block on its real width, so it sits under the title.
    let block_w = HINTS
        .iter()
        .map(|(k, d)| k.chars().count() + 2 + d.chars().count())
        .max()
        .unwrap_or(0);
    let block_w = u16::try_from(block_w).unwrap_or(area.w).min(area.w);
    let left = area.x + area.w.saturating_sub(block_w) / 2;
    for (keys, desc) in HINTS {
        if y >= area.bottom() {
            return;
        }
        let x = surface.set_str(left, y, keys, key_style, area.right());
        surface.set_str(x + 2, y, desc, theme.text, area.right());
        y = y.saturating_add(1);
    }
}

fn draw_centered(surface: &mut Surface, area: Rect, y: u16, text: &str, style: Style) {
    if y >= area.bottom() {
        return;
    }
    let w = u16::try_from(text.chars().count()).unwrap_or(area.w);
    let x = area.x + area.w.saturating_sub(w) / 2;
    surface.set_str(x, y, text, style, area.right());
}
