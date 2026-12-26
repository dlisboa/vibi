//! The message line: the last row of the screen, outside command-line mode.

use crate::core::grid::Grid;

/// How important a message is. The UI picks the style from this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Information, for example "3 lines written".
    Info,
    /// A warning.
    Warn,
    /// An error, for example "E492: Not an editor command".
    Error,
}

/// A message for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// The text.
    pub text: String,
    /// The level.
    pub level: Level,
}

/// The `:` or `/` line that the user edits in command-line mode.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CmdLine {
    /// The char that opened the line: `:`, `/` or `?`.
    pub prefix: char,
    /// The text after the prefix.
    pub text: String,
    /// The cursor position in `text`, in chars.
    pub cursor: usize,
    /// While browsing the history: the entry shown now.
    pub history_index: Option<usize>,
    /// While browsing the history: the text typed before, which filters
    /// the entries.
    pub typed: String,
    /// While completing with `<Tab>`: the matches and the one shown.
    pub completion: Option<Completion>,
    /// Text shown instead of the prefix, for a prompt such as
    /// `rename: `. Empty for `:`, `/` and `?`.
    pub label: String,
}

/// One completion match in the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionItem {
    /// The text inserted into the command line.
    pub text: String,
    /// Optional documentation, for the last row of the completion grid.
    pub doc: Option<String>,
}

/// The state of `<Tab>` completion in the command line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Completion {
    /// The matches.
    pub items: Vec<CompletionItem>,
    /// The match shown now.
    pub index: usize,
    /// Where the completed word starts in the text, in bytes.
    pub start: usize,
    /// What the matches are, for the title of the grid: `commands`, `files`.
    pub title: &'static str,
    /// The word as the user typed it, before the first match replaced it.
    pub typed: String,
}

impl Completion {
    /// The most rows of the grid.
    pub const MAX_ROWS: usize = 8;
    /// The widest label of a cell, in cells. A longer one is cut.
    pub const MAX_LABEL: usize = 30;

    /// The shape of the grid on a screen of `w` × `h` cells (the whole
    /// screen, with the status line and the command line). The grid has a
    /// border of one cell, and a row for the documentation.
    pub fn grid(&self, w: u16, h: u16) -> Grid {
        let (w, h) = if w == 0 { (80, 24) } else { (w, h) };
        let label_w: Vec<usize> = self
            .items
            .iter()
            .map(|i| i.text.chars().count().min(Self::MAX_LABEL))
            .collect();
        let max_rows = Self::MAX_ROWS.min(usize::from(h).saturating_sub(5));
        Grid::new(&label_w, usize::from(w).saturating_sub(2), max_rows)
    }
}
