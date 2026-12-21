//! The LSP data that a document keeps: its diagnostics, and the changes
//! that the server has not seen yet.
//!
//! `lsp::client` and the app fill these. The editor only maps the
//! diagnostics through edits and records changes; it does not talk to a
//! server.

use ropey::Rope;

use crate::core::changeset::ChangeSet;

/// How bad a diagnostic is. The numbers are the LSP values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// 1
    Error,
    /// 2
    Warning,
    /// 3
    Info,
    /// 4
    Hint,
}

impl Severity {
    /// The LSP number.
    pub fn to_lsp(self) -> i64 {
        match self {
            Severity::Error => 1,
            Severity::Warning => 2,
            Severity::Info => 3,
            Severity::Hint => 4,
        }
    }

    /// The severity for an LSP number. A missing number is an error, as
    /// most servers mean.
    pub fn from_lsp(n: Option<i64>) -> Self {
        match n {
            Some(2) => Severity::Warning,
            Some(3) => Severity::Info,
            Some(4) => Severity::Hint,
            _ => Severity::Error,
        }
    }
}

/// One diagnostic of a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// The chars it covers, `(start, end)`. Edits map it.
    pub range: (usize, usize),
    /// How bad it is.
    pub severity: Severity,
    /// The text.
    pub message: String,
    /// The tool that made it, for example `rustc`.
    pub source: Option<String>,
    /// The code, for example `E0308`.
    pub code: Option<String>,
}

/// The kind of an LSP inlay hint (`InlayHintKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlayHintKind {
    /// 1: a type annotation, such as `: i32`.
    Type,
    /// 2: a parameter name, such as `count:`.
    Parameter,
}

impl InlayHintKind {
    /// The hint kind for an LSP `InlayHintKind` number.
    pub fn from_lsp(n: Option<i64>) -> Option<Self> {
        match n {
            Some(1) => Some(Self::Type),
            Some(2) => Some(Self::Parameter),
            _ => None,
        }
    }
}

/// One inline LSP inlay hint on a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlayHint {
    /// The char index where the hint appears. Edits map it until a fresh
    /// server reply replaces the list.
    pub pos: usize,
    /// The hint label without optional padding spaces.
    pub label: String,
    /// Type or parameter kind, if the server sent one.
    pub kind: Option<InlayHintKind>,
    /// Add a leading space before `label`.
    pub padding_left: bool,
    /// Add a trailing space after `label`.
    pub padding_right: bool,
}

impl InlayHint {
    /// The text drawn inline, including optional padding spaces. Line
    /// breaks are flattened to spaces so a hint never splits a row.
    pub fn display_text(&self) -> String {
        let clean = self.label.replace(['\r', '\n'], " ");
        let left = if self.padding_left { " " } else { "" };
        let right = if self.padding_right { " " } else { "" };
        format!("{left}{clean}{right}")
    }
}

/// A change that the server has not seen yet.
#[derive(Debug, Clone)]
pub enum LspChange {
    /// A changeset and the text before it. It becomes incremental edits.
    Edit(ChangeSet, Rope),
    /// The text changed in a way without a changeset (undo, redo,
    /// reload): send the whole text.
    Full,
}

/// The sync state of a document that a server has open.
#[derive(Debug, Clone, Default)]
pub struct DocLsp {
    /// The server, as `lsp::registry::ServerId.0`.
    pub server: u32,
    /// The version of the last `didOpen` or `didChange`.
    pub version: i64,
    /// The changes since the last `didChange`.
    pub changes: Vec<LspChange>,
    /// True after a save, until `didSave` is sent.
    pub saved: bool,
}

/// The most severe diagnostic that covers `pos`. An empty range covers
/// the char at its start.
pub fn diagnostic_at(diagnostics: &[Diagnostic], pos: usize) -> Option<&Diagnostic> {
    let covers = |d: &&Diagnostic| d.range.0 <= pos && pos < d.range.1.max(d.range.0 + 1);
    diagnostics.iter().filter(covers).min_by_key(|d| d.severity)
}

/// A request from a command to the language server of the current
/// buffer. Commands push it to `Editor::lsp_requests`; the app sends it
/// after the document sync and handles the reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LspRequest {
    /// `gd`, `gD`, `gy`, `gI`.
    Goto(GotoKind),
    /// `gr`: fill the quickfix list.
    References,
    /// `K`: a popup.
    Hover,
    /// `<Space>r`: rename the symbol to the text.
    Rename(String),
    /// `<Space>a`: a menu of code actions.
    CodeActions,
    /// A pick in the code action menu.
    PickCodeAction(usize),
    /// `:format` (`None`) or `gq` (a char range).
    Format(Option<(usize, usize)>),
    /// `=`: format a char range with the server if it can format a range,
    /// else set the indent of the lines as before (`commands::operators`).
    Reindent((usize, usize)),
    /// `<C-x><C-o>` or the automatic trigger in insert mode.
    Completion,
    /// The pick in the completion menu: the index of the item.
    AcceptCompletion(usize),
    /// `<C-k>` in insert mode: the signature on the message line.
    SignatureHelp,
}

/// The targets of the goto commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GotoKind {
    /// `gd`
    Definition,
    /// `gD`
    Declaration,
    /// `gy`
    TypeDefinition,
    /// `gI`
    Implementation,
}

impl GotoKind {
    /// The LSP method.
    pub fn method(self) -> &'static str {
        match self {
            GotoKind::Definition => "textDocument/definition",
            GotoKind::Declaration => "textDocument/declaration",
            GotoKind::TypeDefinition => "textDocument/typeDefinition",
            GotoKind::Implementation => "textDocument/implementation",
        }
    }

    /// The name for "No … found".
    pub fn noun(self) -> &'static str {
        match self {
            GotoKind::Definition => "definition",
            GotoKind::Declaration => "declaration",
            GotoKind::TypeDefinition => "type definition",
            GotoKind::Implementation => "implementation",
        }
    }
}
