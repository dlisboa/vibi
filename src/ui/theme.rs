//! The theme: one `Style` for each part of the UI, and the syntax scopes.
//!
//! The UI parts are fields, so that a missing style is a compile error.
//! Syntax colors are dotted scope names (`keyword`, `function.method`),
//! because the grammars name them: `get` falls back to the parent scope.
//! `config::themes` builds a theme from a `Palette`.

use super::style::Style;

/// An RGB color.
pub type Rgb = (u8, u8, u8);

/// True if `rgb` is a dark background: relative luminance under 0.5.
pub fn is_dark(rgb: Rgb) -> bool {
    let (r, g, b) = (f64::from(rgb.0), f64::from(rgb.1), f64::from(rgb.2));
    (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0 < 0.5
}

/// The colors that a theme is made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// True for a light background.
    pub light: bool,
    /// The background: the terminal's, if it told vibi, else a guess.
    pub bg: Rgb,
    /// The normal text color, for the shades. Text itself uses the
    /// terminal's foreground.
    pub fg: Rgb,
    /// Dim text.
    pub fg_dim: Rgb,
    /// Comments.
    pub comment: Rgb,
    /// Red.
    pub red: Rgb,
    /// Orange.
    pub orange: Rgb,
    /// Yellow.
    pub yellow: Rgb,
    /// Green.
    pub green: Rgb,
    /// Cyan.
    pub cyan: Rgb,
    /// Blue.
    pub blue: Rgb,
    /// Purple.
    pub purple: Rgb,
}

/// The styles of the UI parts. `config::themes` builds the values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    /// The palette that the styles come from.
    pub palette: Palette,
    /// Syntax styles by dotted scope name, for `get`.
    pub scopes: Vec<(&'static str, Style)>,
    /// Text and the editor background.
    pub text: Style,
    /// Line numbers.
    pub gutter: Style,
    /// The line number of the cursor line.
    pub gutter_current: Style,
    /// The background of the cursor line.
    pub cursorline: Style,
    /// The mode label in normal mode.
    pub status_normal: Style,
    /// The mode label in insert mode.
    pub status_insert: Style,
    /// The mode label in command-line mode.
    pub status_command: Style,
    /// The mode label in the visual modes.
    pub status_visual: Style,
    /// The mode label in replace mode.
    pub status_replace: Style,
    /// The status line of the focused view.
    pub status_text: Style,
    /// The status line of other views (Phase 2).
    pub status_inactive: Style,
    /// An information message.
    pub message_info: Style,
    /// An error message.
    pub message_error: Style,
    /// A search match (Task 1.10).
    pub search_match: Style,
    /// A visual selection (Phase 2).
    pub selection: Style,
    /// The `~` on rows after the end of the file.
    pub tilde: Style,
    /// The body of a popup.
    pub popup: Style,
    /// The border and title of a popup.
    pub popup_border: Style,
    /// The selected item of a menu.
    pub popup_selected: Style,
    /// The current line in a popup, for example in the picker preview. The
    /// cursor line of the editor is too close to the color of a popup.
    pub popup_cursorline: Style,
    /// A key in the which-key popup.
    pub which_key_key: Style,
    /// The gutter sign and message of an error diagnostic.
    pub diagnostic_error: Style,
    /// The same, for a warning.
    pub diagnostic_warning: Style,
    /// The same, for an information or a hint.
    pub diagnostic_info: Style,
    /// A cursor other than the primary cursor (the terminal shows only
    /// one cursor, so the others are drawn).
    pub secondary_cursor: Style,
    /// Highlight of the bracket under the cursor and its match.
    pub match_bracket: Style,
    /// Vertical indent guides (`│`).
    pub indent_guide: Style,
    /// Whitespace markers (`·`, `→`, `⏎`).
    pub whitespace: Style,
    /// The `colorcolumn` vertical guide background.
    pub colorcolumn: Style,
    /// Dimmed text in inactive split windows.
    pub text_inactive: Style,
    /// Added line marker (`▎`) in the diff gutter.
    pub diff_add: Style,
    /// Changed line marker (`▎`) in the diff gutter.
    pub diff_change: Style,
    /// Deleted line marker (`▎`) in the diff gutter.
    pub diff_delete: Style,
    /// In-place `:s` live preview replacement highlight.
    pub preview: Style,
    /// Inline LSP inlay hints (`ui.virtual.inlay-hint`).
    pub inlay_hint: Style,
}

impl Theme {
    /// The style of a row in a popup list.
    pub fn popup_row(&self, selected: bool) -> Style {
        if selected {
            self.popup_selected
        } else {
            self.popup
        }
    }

    /// The style of `scope`. A scope that is not in the theme falls back to
    /// its parent: `function.method`, then `function`. No match gives the
    /// empty style (the terminal's colors).
    pub fn get(&self, scope: &str) -> Style {
        let mut scope = scope;
        loop {
            if let Some((_, style)) = self.scopes.iter().find(|(s, _)| *s == scope) {
                return *style;
            }
            match scope.rsplit_once('.') {
                Some((parent, _)) => scope = parent,
                None => return Style::new(),
            }
        }
    }
}
