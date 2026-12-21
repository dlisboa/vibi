//! The built-in themes, made from palettes.
//!
//! A theme does not paint the text background or foreground: text uses
//! the terminal's colors, so vibi fits any terminal theme. The other
//! backgrounds (cursor line, status line, popups, selection) are shades
//! between the background and the foreground. When the terminal tells vibi
//! its background color (`term::probe`), the shades start from that color.
//!
//! ```text
//! terminal bg ──▶ resolve ──▶ dark or light palette, bg = terminal bg ──▶ from_palette ──▶ Theme
//! ```
//!
//! A new theme is a new `Palette`. The accents follow the Tokyo Night
//! palettes (night and day).

use super::options::ThemeChoice;
use crate::ui::style::{Color, Modifiers, Style};
use crate::ui::theme::{Palette, Rgb, Theme, is_dark};

/// The dark palette for a terminal with background `bg`.
pub fn dark_palette(bg: Option<Rgb>) -> Palette {
    Palette {
        light: false,
        bg: bg.unwrap_or((0x1a, 0x1b, 0x26)),
        fg: (0xc0, 0xca, 0xf5),
        fg_dim: (0x73, 0x7a, 0xa2),
        comment: (0x6c, 0x74, 0x9c),
        red: (0xf7, 0x76, 0x8e),
        orange: (0xff, 0x9e, 0x64),
        yellow: (0xe0, 0xaf, 0x68),
        green: (0x9e, 0xce, 0x6a),
        cyan: (0x7d, 0xcf, 0xff),
        blue: (0x7a, 0xa2, 0xf7),
        purple: (0xbb, 0x9a, 0xf7),
    }
}

/// The light palette for a terminal with background `bg`.
pub fn light_palette(bg: Option<Rgb>) -> Palette {
    Palette {
        light: true,
        bg: bg.unwrap_or((0xff, 0xff, 0xff)),
        fg: (0x34, 0x3b, 0x58),
        fg_dim: (0x6a, 0x6f, 0x87),
        comment: (0x84, 0x8c, 0xb5),
        red: (0xc6, 0x1f, 0x4f),
        orange: (0xa0, 0x4f, 0x00),
        yellow: (0x7a, 0x5c, 0x2e),
        green: (0x48, 0x66, 0x2a),
        cyan: (0x00, 0x66, 0x88),
        blue: (0x24, 0x63, 0xc8),
        purple: (0x7e, 0x3a, 0xd4),
    }
}

/// The dark theme for an unknown background.
pub fn dark() -> Theme {
    from_palette(&dark_palette(None))
}

/// The light theme for an unknown background.
pub fn light() -> Theme {
    from_palette(&light_palette(None))
}

/// The theme for `choice`. `background` is the terminal's background, if
/// it answered; `appearance_dark` reads the macOS appearance, and runs only
/// when the terminal did not answer.
pub fn resolve(
    choice: &ThemeChoice,
    background: Option<Rgb>,
    appearance_dark: impl FnOnce() -> bool,
) -> Theme {
    let dark_bg = match choice {
        ThemeChoice::Custom(theme) => return theme(),
        ThemeChoice::Dark => true,
        ThemeChoice::Light => false,
        ThemeChoice::Auto => background.map_or_else(appearance_dark, is_dark),
    };
    // A background of the wrong kind (a light theme forced on a dark
    // terminal) is not a base for the shades.
    let bg = background.filter(|&b| is_dark(b) == dark_bg);
    from_palette(&if dark_bg {
        dark_palette(bg)
    } else {
        light_palette(bg)
    })
}

/// The color `t` of the way from `a` to `b`.
fn mix(a: Rgb, b: Rgb, t: f64) -> Color {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded and in 0..=255"
    )]
    let ch = |x: u8, y: u8| {
        (f64::from(x) + (f64::from(y) - f64::from(x)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color::Rgb(ch(a.0, b.0), ch(a.1, b.1), ch(a.2, b.2))
}

fn rgb(c: Rgb) -> Color {
    Color::Rgb(c.0, c.1, c.2)
}

/// Build a theme from a palette.
pub fn from_palette(p: &Palette) -> Theme {
    let shade = |t: f64| mix(p.bg, p.fg, t);
    let pill_fg = if p.light {
        Color::Rgb(0xff, 0xff, 0xff)
    } else {
        rgb(p.bg)
    };
    let pill = |c: Rgb| Style::new().fg(pill_fg).bg(rgb(c)).bold();
    let (status_bg, popup_bg) = (shade(0.10), shade(0.07));
    Theme {
        palette: *p,
        scopes: syntax_scopes(p),
        text: Style::new(),
        gutter: Style::new().fg(shade(0.35)),
        gutter_current: Style::new().fg(shade(0.75)),
        cursorline: Style::new().bg(shade(0.06)),
        status_normal: pill(p.blue),
        status_insert: pill(p.green),
        status_command: pill(p.orange),
        status_visual: pill(p.purple),
        status_replace: pill(p.red),
        status_text: Style::new().fg(shade(0.85)).bg(status_bg),
        status_inactive: Style::new().fg(shade(0.5)).bg(shade(0.04)),
        message_info: Style::new().fg(rgb(p.cyan)),
        message_error: Style::new().fg(rgb(p.red)).bold(),
        search_match: Style::new().bg(mix(p.bg, p.yellow, 0.35)),
        selection: Style::new().bg(mix(p.bg, p.blue, 0.28)),
        tilde: Style::new().fg(shade(0.25)),
        popup: Style::new().fg(rgb(p.fg)).bg(popup_bg),
        popup_border: Style::new().fg(rgb(p.blue)).bg(popup_bg),
        popup_cursorline: Style::new().bg(shade(0.17)),
        popup_selected: Style::new().fg(rgb(p.fg)).bg(mix(p.bg, p.blue, 0.3)).bold(),
        which_key_key: Style::new().fg(rgb(p.orange)).bg(popup_bg).bold(),
        diagnostic_error: Style::new().fg(rgb(p.red)),
        diagnostic_warning: Style::new().fg(rgb(p.yellow)),
        diagnostic_info: Style::new().fg(rgb(p.blue)),
        secondary_cursor: Style::new().fg(rgb(p.bg)).bg(rgb(p.fg_dim)),
        match_bracket: Style::new().bg(mix(p.bg, p.cyan, 0.28)).bold(),
        indent_guide: Style::new().fg(shade(0.18)),
        whitespace: Style::new().fg(shade(0.25)),
        colorcolumn: Style::new().bg(shade(0.05)),
        text_inactive: Style::new().fg(shade(0.55)),
        diff_add: Style::new().fg(rgb(p.green)),
        diff_change: Style::new().fg(rgb(p.blue)),
        diff_delete: Style::new().fg(rgb(p.red)),
        preview: Style::new().bg(mix(p.bg, p.green, 0.28)).bold(),
        inlay_hint: Style::new().fg(rgb(p.comment)).italic(),
    }
}

/// The syntax scopes: the names of the tree-sitter highlight queries.
fn syntax_scopes(p: &Palette) -> Vec<(&'static str, Style)> {
    let fg = |c: Rgb| Style::new().fg(rgb(c));
    vec![
        ("keyword", fg(p.purple)),
        ("keyword.control", fg(p.purple)),
        ("function", fg(p.blue)),
        ("function.macro", fg(p.cyan)),
        ("type", fg(p.cyan)),
        ("type.builtin", fg(p.cyan)),
        ("constructor", fg(p.orange)),
        ("string", fg(p.green)),
        ("string.escape", fg(p.cyan)),
        (
            "comment",
            Style {
                mods: Modifiers::ITALIC,
                ..fg(p.comment)
            },
        ),
        ("constant", fg(p.orange)),
        ("constant.builtin", fg(p.orange)),
        ("number", fg(p.orange)),
        ("boolean", fg(p.orange)),
        ("variable", Style::new()),
        ("variable.builtin", fg(p.red)),
        ("variable.parameter", fg(p.yellow)),
        ("property", fg(p.green)),
        ("attribute", fg(p.yellow)),
        ("label", fg(p.blue)),
        ("namespace", fg(p.cyan)),
        ("operator", fg(p.cyan)),
        ("punctuation", fg(p.fg_dim)),
        ("tag", fg(p.red)),
        (
            "markup.heading",
            Style {
                mods: Modifiers::BOLD,
                ..fg(p.blue)
            },
        ),
        ("markup.link", fg(p.cyan)),
        (
            "markup.link.url",
            Style {
                mods: Modifiers::UNDERLINE,
                ..fg(p.comment)
            },
        ),
        ("markup.raw", fg(p.green)),
        (
            "markup.bold",
            Style {
                mods: Modifiers::BOLD,
                ..fg(p.orange)
            },
        ),
        (
            "markup.italic",
            Style {
                mods: Modifiers::ITALIC,
                ..fg(p.yellow)
            },
        ),
        (
            "ui.virtual.inlay-hint",
            Style {
                mods: Modifiers::ITALIC,
                ..fg(p.comment)
            },
        ),
    ]
}
