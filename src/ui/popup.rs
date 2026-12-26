//! Popups: a bordered box, placed on the screen.
//!
//! `place` finds a rect for a box of a wanted size near an anchor and
//! clamps it into the screen. `draw_box` draws the rounded border, the
//! optional title and the background. `draw_large_box` and
//! `split_preview` make the frame of a picker: a list, and a preview of the
//! selected row. `wrap_words` breaks a text into lines that fit in a box.

use super::style::Style;
use super::surface::Surface;
use super::theme::Theme;
use crate::core::rect::Rect;

/// The narrowest popup body with a preview beside the list, in cells.
const MIN_PREVIEW_BODY: u16 = 40;

/// Where a popup goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    /// At the bottom right of the screen, above the status line.
    BottomRight,
    /// Directly above the command line, aligned to the left edge.
    AboveCmdline,
    /// Below the cell, or above it if there is no room below.
    Cursor(u16, u16),
    /// In the middle of the screen.
    Center,
}

/// The rect for a box of `w` × `h` cells at `anchor`, clamped into `screen`.
pub fn place(anchor: Anchor, w: u16, h: u16, screen: Rect) -> Rect {
    let usable = usable_area(anchor, screen);
    let (w, h) = (w.min(usable.w), h.min(usable.h));
    if w == 0 || h == 0 {
        return Rect::new(usable.x, usable.y, w, h);
    }
    let (x, y) = match anchor {
        Anchor::BottomRight => (usable.right() - w, usable.bottom() - h),
        Anchor::AboveCmdline => (usable.x, usable.bottom() - h),
        Anchor::Center => (usable.x + (usable.w - w) / 2, usable.y + (usable.h - h) / 2),
        Anchor::Cursor(cx, cy) => place_near_cursor(cx, cy, w, h, usable),
    };
    Rect::new(x, y, w, h)
}

/// The area a popup may use: above the status line when the screen has room,
/// else above the command line.
fn usable_area(anchor: Anchor, screen: Rect) -> Rect {
    let reserve = match anchor {
        Anchor::BottomRight | Anchor::AboveCmdline | Anchor::Cursor(_, _) if screen.h > 2 => 2,
        _ => 1,
    };
    screen.split_bottom(reserve).0
}

/// Prefer below `(cx, cy)`, flip above if there is no room below, and
/// clamp into `usable`.
fn place_near_cursor(cx: u16, cy: u16, w: u16, h: u16, usable: Rect) -> (u16, u16) {
    let below = cy.saturating_add(1);
    let y = if below.saturating_add(h) <= usable.bottom() {
        below
    } else {
        cy.saturating_sub(h)
    };
    let x = cx.clamp(usable.x, usable.right() - w);
    let y = y.clamp(usable.y, usable.bottom() - h);
    (x, y)
}

/// `percent` of a width or a height of `cells`, rounded down. The product
/// is a `u32`: 85% of 772 cells does not fit in a `u16`.
pub fn percent_of(cells: u16, percent: u16) -> u16 {
    let part = u32::from(cells) * u32::from(percent) / 100;
    u16::try_from(part).unwrap_or(u16::MAX)
}

/// Shrink `rect` horizontally by `pad` cells on each side.
pub fn pad_x(rect: Rect, pad: u16) -> Rect {
    let x = rect.x.saturating_add(pad).min(rect.right());
    let w = rect.w.saturating_sub(pad.saturating_mul(2));
    Rect::new(x, rect.y, w, rect.h)
}

/// Draw a box: background, rounded border (`╭╮╰╯─│`), and an optional
/// title in the top border. Return the inner rect.
pub fn draw_box(
    surface: &mut Surface,
    rect: Rect,
    title: &str,
    border: Style,
    body: Style,
) -> Rect {
    if rect.w < 2 || rect.h < 2 {
        return Rect::default();
    }
    surface.fill(rect, body);
    let (right, bottom) = (rect.right() - 1, rect.bottom() - 1);
    for x in rect.x + 1..right {
        surface.set_str(x, rect.y, "─", border, rect.right());
        surface.set_str(x, bottom, "─", border, rect.right());
    }
    for y in rect.y + 1..bottom {
        surface.set_str(rect.x, y, "│", border, rect.right());
        surface.set_str(right, y, "│", border, rect.right());
    }
    for (x, y, c) in [
        (rect.x, rect.y, "╭"),
        (right, rect.y, "╮"),
        (rect.x, bottom, "╰"),
        (right, bottom, "╯"),
    ] {
        surface.set_str(x, y, c, border, rect.right());
    }
    if !title.is_empty() && rect.w > 4 {
        let max_x = right.saturating_sub(1);
        surface.set_str(rect.x + 2, rect.y, &format!(" {title} "), border, max_x);
    }
    rect.inner(1)
}

/// Draw the box of a large popup in the middle of `screen`: 85% of its
/// width and 80% of its height, but at least `min_h` rows. Return the inner
/// rect.
pub fn draw_large_box(
    surface: &mut Surface,
    screen: Rect,
    min_h: u16,
    title: &str,
    theme: &Theme,
) -> Rect {
    let w = percent_of(screen.w, 85).max(24).min(screen.w);
    let h = percent_of(screen.h, 80)
        .max(min_h)
        .min(screen.h.saturating_sub(2));
    let rect = place(Anchor::Center, w, h, screen);
    draw_box(surface, rect, title, theme.popup_border, theme.popup)
}

/// Split `body` into a list, `percent` of the width, and a preview at the
/// right of it. Draw the line between them. A body of less than
/// `MIN_PREVIEW_BODY` cells has no preview.
pub fn split_preview(
    surface: &mut Surface,
    body: Rect,
    percent: u16,
    theme: &Theme,
) -> (Rect, Option<Rect>) {
    if body.w < MIN_PREVIEW_BODY {
        return (body, None);
    }
    let (list, rest) = body.split_left(percent_of(body.w, percent));
    let (line, preview) = rest.split_left(1);
    for y in line.y..line.bottom() {
        surface.set_str(line.x, y, "│", theme.popup_border, line.right());
    }
    (list, Some(preview))
}

/// The first line of a preview with `height` rows of a text of `total`
/// lines. The line `target` is a third of the way down.
pub fn preview_top(target: usize, total: usize, height: usize) -> usize {
    target
        .saturating_sub(height / 3)
        .min(total.saturating_sub(height))
}

/// Wrap the words of `text` into lines of at most `width` chars. A longer
/// word has a line of its own. Each run of white space becomes one space.
pub fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let len = line.chars().count();
        if len > 0 && len + 1 + word.chars().count() > width {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_target_of_a_preview_is_a_third_down() {
        assert_eq!(preview_top(50, 100, 9), 47);
        assert_eq!(preview_top(1, 100, 9), 0);
        assert_eq!(preview_top(99, 100, 9), 91);
        assert_eq!(preview_top(3, 5, 9), 0);
    }

    #[test]
    fn a_percentage_of_a_large_size_does_not_overflow() {
        assert_eq!(percent_of(80, 85), 68);
        assert_eq!(percent_of(772, 85), 656);
        assert_eq!(percent_of(u16::MAX, 45), 29490);
        assert_eq!(percent_of(u16::MAX, 100), u16::MAX);
    }

    #[test]
    fn wrap_words_breaks_between_words_only() {
        assert_eq!(wrap_words("one  two\tthree", 7), ["one two", "three"]);
        assert_eq!(wrap_words("a longword b", 4), ["a", "longword", "b"]);
        assert_eq!(wrap_words("  ", 4), Vec::<String>::new());
    }
}
