//! Editor options: the settings that `:set` changes and that
//! `user_config.rs` can set at build time.

use crate::core::wrap::{WrapConfig, indicator_width};

/// One piece of information in the status line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusSegment {
    /// Colored mode pill (`NOR`, `INS`, `VIS`, …).
    Mode,
    /// Buffer display name (`main.rs` or `[No Name]`).
    FileName,
    /// `[+]` when the buffer has unsaved edits.
    Modified,
    /// `[RO]` when the file is read-only.
    ReadOnly,
    /// Git branch read from `.git/HEAD`.
    GitBranch,
    /// Error and warning counts for the buffer.
    Diagnostics,
    /// Language server indicator when a server is attached.
    LspStatus,
    /// Cursor count when there is more than one cursor.
    Cursors,
    /// Active macro recording (`recording @q`).
    Recording,
    /// Search match count (`[3/12]`) when search highlight is active.
    Search,
    /// Cursor position (`line:col`, 1-based).
    Position,
    /// Scroll percentage through the file (`40%`).
    Percent,
    /// Language id (`rust`, `python`, …).
    FileType,
    /// Line ending (`LF` or `CRLF`).
    LineEnding,
    /// Character encoding (`UTF-8`).
    Encoding,
    /// A single blank separator.
    Spacer,
}

/// Which segments appear on the left, center and right of the status line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusLayout {
    /// Segments aligned to the left edge.
    pub left: Vec<StatusSegment>,
    /// Segments centered in the status line.
    pub center: Vec<StatusSegment>,
    /// Segments aligned to the right edge.
    pub right: Vec<StatusSegment>,
}

impl Default for StatusLayout {
    fn default() -> Self {
        Self {
            left: vec![
                StatusSegment::Mode,
                StatusSegment::FileName,
                StatusSegment::Modified,
                StatusSegment::ReadOnly,
                StatusSegment::GitBranch,
                StatusSegment::Recording,
                StatusSegment::Cursors,
            ],
            center: Vec::new(),
            right: vec![
                StatusSegment::Diagnostics,
                StatusSegment::Search,
                StatusSegment::FileType,
                StatusSegment::LspStatus,
                StatusSegment::Position,
                StatusSegment::Percent,
            ],
        }
    }
}

/// When to draw end-of-line inline diagnostic text (`■ message`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InlineDiagnostics {
    /// Never show inline diagnostics.
    Off,
    /// Show inline diagnostics only on the cursor line (default).
    #[default]
    CursorLine,
    /// Show inline diagnostics on every line that has one.
    All,
}

/// Where the output popup of `:sh` goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShellPopup {
    /// In the middle of the screen (default).
    #[default]
    Center,
    /// Directly above the command line, over the full width, and short,
    /// so that it does not take the eye from the text.
    AboveCmdline,
}

/// One column kind in the view gutter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GutterKind {
    /// Diagnostic sign (`●`) when the buffer has diagnostics.
    Diagnostics,
    /// Line numbers (absolute or relative).
    LineNumbers,
    /// Git diff bar (`▎`) when the buffer has diff marks.
    Diff,
    /// One blank column.
    Spacer,
}

/// All editor options, with their defaults in `Default`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each bool is an independent on/off option, as in vi's :set"
)]
pub struct Options {
    /// The width of a tab stop, in cells.
    pub tab_width: usize,
    /// Insert spaces for `<Tab>`.
    pub expand_tab: bool,
    /// The minimum number of lines to keep above and below the cursor.
    pub scrolloff: usize,
    /// Show line numbers in the gutter.
    pub number: bool,
    /// Show line numbers relative to the cursor line.
    pub relative_number: bool,
    /// Highlight the line of the cursor.
    pub cursorline: bool,
    /// Highlight the bracket under the cursor and its match.
    pub match_brackets: bool,
    /// Show vertical indent guides (`│`) in leading indentation.
    pub indent_guides: bool,
    /// Show whitespace markers (`·`, `→`, `⏎`).
    pub show_whitespace: bool,
    /// Highlight a vertical guide column (1-based), or `None`.
    pub colorcolumn: Option<usize>,
    /// Wrap long lines onto multiple screen rows.
    pub soft_wrap: bool,
    /// Wrap at word boundaries (whitespace) when `soft_wrap` is on.
    pub linebreak: bool,
    /// Keep wrapped continuation rows aligned with the line's indentation.
    pub breakindent: bool,
    /// Subtle prefix shown before wrapped continuation text (for example `↪ `).
    pub wrap_indicator: Option<String>,
    /// Insert the closing bracket or quote when the opening one is typed.
    pub autopairs: bool,
    /// Use the mouse: click to move the cursor, drag to select, wheel to
    /// scroll. When off, the terminal keeps the mouse.
    pub mouse: bool,
    /// When to render inline diagnostic text at end of line.
    pub inline_diagnostics: InlineDiagnostics,
    /// Where the output popup of `:sh` goes.
    pub shell_popup: ShellPopup,
    /// How long to wait after a lone Esc byte, in milliseconds.
    pub esc_timeout_ms: u64,
    /// How long to wait before the which-key popup shows.
    pub which_key_delay_ms: u64,
    /// The theme: from the terminal background, dark, light or your own.
    pub theme: ThemeChoice,
    /// Which segments the status line shows.
    pub statusline: StatusLayout,
    /// Which columns the gutter shows, left to right.
    pub gutters: Vec<GutterKind>,
}

/// Which theme vibi uses.
#[derive(Debug, Clone, Copy, Default)]
pub enum ThemeChoice {
    /// Dark or light, from the terminal background (or the macOS
    /// appearance, if the terminal does not tell).
    #[default]
    Auto,
    /// The dark theme.
    Dark,
    /// The light theme.
    Light,
    /// A theme of your own: `ThemeChoice::Custom(my_theme)`.
    Custom(fn() -> crate::ui::theme::Theme),
}

impl Default for Options {
    fn default() -> Self {
        Self {
            tab_width: 4,
            expand_tab: true,
            scrolloff: 5,
            number: true,
            relative_number: false,
            cursorline: true,
            match_brackets: true,
            indent_guides: false,
            show_whitespace: false,
            colorcolumn: None,
            soft_wrap: false,
            linebreak: true,
            breakindent: true,
            wrap_indicator: Some("↪ ".to_string()),
            autopairs: true,
            mouse: true,
            inline_diagnostics: InlineDiagnostics::CursorLine,
            shell_popup: ShellPopup::Center,
            esc_timeout_ms: 25,
            which_key_delay_ms: 300,
            theme: ThemeChoice::Auto,
            statusline: StatusLayout::default(),
            gutters: vec![
                GutterKind::Diagnostics,
                GutterKind::LineNumbers,
                GutterKind::Diff,
            ],
        }
    }
}

/// Two choices are equal if they are the same variant. Function pointers
/// have no reliable equality, so two `Custom` choices are always equal.
impl PartialEq for ThemeChoice {
    fn eq(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

impl Eq for ThemeChoice {}

impl Options {
    /// Build a `WrapConfig` for a text body of `body_width` cells.
    #[must_use]
    pub fn wrap_config(&self, body_width: usize) -> WrapConfig {
        let ind_w = self.wrap_indicator.as_deref().map_or(0, indicator_width);
        WrapConfig {
            body_width,
            tab_width: self.tab_width,
            linebreak: self.linebreak,
            breakindent: self.breakindent,
            indicator_width: ind_w,
        }
    }
}
