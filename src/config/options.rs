//! Editor options: the settings that `:set` changes and that
//! `user_config.rs` can set at build time.

use std::collections::BTreeMap;

/// Per-language or buffer-local indentation overrides.
///
/// A `None` field falls back to the global `Options::tab_width` or
/// `Options::expand_tab`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndentConfig {
    /// Width of a tab stop in cells, or `None` to inherit `Options::tab_width`.
    pub tab_width: Option<usize>,
    /// Insert spaces for `<Tab>`, or `None` to inherit `Options::expand_tab`.
    pub expand_tab: Option<bool>,
}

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
    /// Per-language indentation overrides, keyed by LSP language id
    /// (`"go"`, `"makefile"`, `"ruby"`, …).
    pub per_language: BTreeMap<&'static str, IndentConfig>,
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
            per_language: BTreeMap::new(),
            scrolloff: 5,
            number: true,
            relative_number: false,
            cursorline: true,
            match_brackets: true,
            indent_guides: false,
            show_whitespace: false,
            colorcolumn: None,
            soft_wrap: false,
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
    /// Set `tab_width` and `expand_tab` for `language`.
    pub fn set_language_indent(
        &mut self,
        language: &'static str,
        tab_width: usize,
        expand_tab: bool,
    ) {
        self.per_language.insert(
            language,
            IndentConfig {
                tab_width: Some(tab_width.max(1)),
                expand_tab: Some(expand_tab),
            },
        );
    }

    /// Effective tab width for `language`, falling back to `self.tab_width`.
    /// Always at least 1.
    pub fn tab_width_for(&self, language: Option<&str>) -> usize {
        language
            .and_then(|lang| self.per_language.get(lang))
            .and_then(|cfg| cfg.tab_width)
            .unwrap_or(self.tab_width)
            .max(1)
    }

    /// Effective `expand_tab` for `language`, falling back to `self.expand_tab`.
    pub fn expand_tab_for(&self, language: Option<&str>) -> bool {
        language
            .and_then(|lang| self.per_language.get(lang))
            .and_then(|cfg| cfg.expand_tab)
            .unwrap_or(self.expand_tab)
    }
}
