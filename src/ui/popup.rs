//! Popups: a bordered box, placed on the screen.
//!
//! `place` finds a rect for a box of a wanted size near an anchor and
//! clamps it into the screen. `draw_box` draws the rounded border, the
//! optional title and the background. `wrap_words` breaks a text into
//! lines that fit in a box.

use super::style::Style;
use super::surface::Surface;
use crate::core::rect::Rect;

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
    fn wrap_words_breaks_between_words_only() {
        assert_eq!(wrap_words("one  two\tthree", 7), ["one two", "three"]);
        assert_eq!(wrap_words("a longword b", 4), ["a", "longword", "b"]);
        assert_eq!(wrap_words("  ", 4), Vec::<String>::new());
    }
}
