//! Colors, text attributes and styles.
//!
//! A `Style` has optional parts. `None` means "keep what is below": the
//! UI draws layers (the text, then the cursor line, then the selection),
//! and `patch` puts one style on top of another.

use std::ops::BitOr;

/// A terminal color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Color {
    /// The terminal's default color.
    Reset,
    /// A color from the 256-color palette.
    Indexed(u8),
    /// A 24-bit color.
    Rgb(u8, u8, u8),
}

/// The 16 basic colors, as xterm shows them.
const BASIC: [(u8, u8, u8); 16] = [
    (0, 0, 0),
    (205, 0, 0),
    (0, 205, 0),
    (205, 205, 0),
    (0, 0, 238),
    (205, 0, 205),
    (0, 205, 205),
    (229, 229, 229),
    (127, 127, 127),
    (255, 0, 0),
    (0, 255, 0),
    (255, 255, 0),
    (92, 92, 255),
    (255, 0, 255),
    (0, 255, 255),
    (255, 255, 255),
];

impl Color {
    /// A 24-bit color from `0xRRGGBB`.
    pub const fn hex(rgb: u32) -> Color {
        let [_, r, g, b] = rgb.to_be_bytes();
        Color::Rgb(r, g, b)
    }

    /// The RGB value of the color, as xterm shows it. `None` for `Reset`.
    pub fn to_rgb(self) -> Option<(u8, u8, u8)> {
        match self {
            Color::Reset => None,
            Color::Rgb(r, g, b) => Some((r, g, b)),
            Color::Indexed(i @ 0..=15) => Some(BASIC[usize::from(i)]),
            Color::Indexed(i @ 16..=231) => Some(cube_color(i - 16)),
            Color::Indexed(i) => {
                let level = 8 + (i - 232) * 10;
                Some((level, level, level))
            }
        }
    }
}

impl Color {
    /// The nearest color of the 256-color palette (the cube and the grays,
    /// not the 16 basic colors, which the terminal theme changes). For a
    /// terminal without 24-bit color. Other colors stay as they are.
    #[must_use]
    pub fn to_256(self) -> Color {
        let Color::Rgb(r, g, b) = self else {
            return self;
        };
        let distance = |(x, y, z): (u8, u8, u8)| {
            let d = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
            d(x, r) + d(y, g) + d(z, b)
        };
        let best = (16..=255u8)
            .min_by_key(|&i| Color::Indexed(i).to_rgb().map_or(i32::MAX, distance))
            .unwrap_or(16);
        Color::Indexed(best)
    }
}

/// A color of the 6×6×6 cube in the 256-color palette.
fn cube_color(i: u8) -> (u8, u8, u8) {
    let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
    (level(i / 36), level((i / 6) % 6), level(i % 6))
}

/// A set of text attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers(u8);

impl Modifiers {
    /// No attribute.
    pub const NONE: Modifiers = Modifiers(0);
    /// Bold.
    pub const BOLD: Modifiers = Modifiers(1);
    /// Italic.
    pub const ITALIC: Modifiers = Modifiers(2);
    /// Straight underline.
    pub const UNDERLINE: Modifiers = Modifiers(4);
    /// Curly underline, for diagnostics.
    pub const UNDERCURL: Modifiers = Modifiers(8);
    /// Swap the foreground and background colors.
    pub const REVERSE: Modifiers = Modifiers(16);
    /// Faint text.
    pub const DIM: Modifiers = Modifiers(32);

    /// True if all attributes in `other` are in `self`.
    pub fn contains(self, other: Modifiers) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for Modifiers {
    type Output = Modifiers;
    fn bitor(self, rhs: Modifiers) -> Modifiers {
        Modifiers(self.0 | rhs.0)
    }
}

/// Colors and attributes for a cell. See the module doc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Style {
    /// The text color.
    pub fg: Option<Color>,
    /// The background color.
    pub bg: Option<Color>,
    /// The color of an underline or undercurl.
    pub underline_color: Option<Color>,
    /// The text attributes.
    pub mods: Modifiers,
}

impl Style {
    /// An empty style: no colors, no attributes.
    pub const fn new() -> Self {
        Self {
            fg: None,
            bg: None,
            underline_color: None,
            mods: Modifiers::NONE,
        }
    }

    /// Set the text color.
    #[must_use]
    pub const fn fg(mut self, color: Color) -> Self {
        self.fg = Some(color);
        self
    }

    /// Set the background color.
    #[must_use]
    pub const fn bg(mut self, color: Color) -> Self {
        self.bg = Some(color);
        self
    }

    /// Set the underline color.
    #[must_use]
    pub const fn underline_color(mut self, color: Color) -> Self {
        self.underline_color = Some(color);
        self
    }

    /// Add text attributes.
    #[must_use]
    pub const fn add(mut self, mods: Modifiers) -> Self {
        self.mods = Modifiers(self.mods.0 | mods.0);
        self
    }

    /// Add bold.
    #[must_use]
    pub const fn bold(self) -> Self {
        self.add(Modifiers::BOLD)
    }

    /// Add italic.
    #[must_use]
    pub const fn italic(self) -> Self {
        self.add(Modifiers::ITALIC)
    }

    /// The style with its text color only.
    #[must_use]
    pub const fn only_fg(self) -> Self {
        Self {
            fg: self.fg,
            ..Self::new()
        }
    }

    /// Put `top` on this style: its set colors win, and the attributes
    /// are merged.
    #[must_use]
    pub fn patch(self, top: Style) -> Style {
        Style {
            fg: top.fg.or(self.fg),
            bg: top.bg.or(self.bg),
            underline_color: top.underline_color.or(self.underline_color),
            mods: self.mods | top.mods,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_overrides_set_fields_and_merges_mods() {
        let base = Style::new()
            .fg(Color::Indexed(1))
            .bg(Color::Indexed(2))
            .bold();
        let top = Style::new().fg(Color::Rgb(1, 2, 3)).italic();
        let out = base.patch(top);
        assert_eq!(out.fg, Some(Color::Rgb(1, 2, 3)));
        assert_eq!(out.bg, Some(Color::Indexed(2)));
        assert!(out.mods.contains(Modifiers::BOLD) && out.mods.contains(Modifiers::ITALIC));
    }

    #[test]
    fn hex_and_rgb() {
        assert_eq!(Color::hex(0x1a_2b_3c), Color::Rgb(0x1a, 0x2b, 0x3c));
        assert_eq!(Color::Indexed(1).to_rgb(), Some((205, 0, 0)));
        assert_eq!(Color::Indexed(16).to_rgb(), Some((0, 0, 0)));
        assert_eq!(Color::Indexed(231).to_rgb(), Some((255, 255, 255)));
        assert_eq!(Color::Indexed(232).to_rgb(), Some((8, 8, 8)));
        assert_eq!(Color::Reset.to_rgb(), None);
    }
}
