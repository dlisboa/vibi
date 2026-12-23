//! The language at a position. A document has one language, and can hold
//! others: `<script>` in HTML, a fence in Markdown (`syntax`). A command
//! that depends on the language (comments, indent, newlines) asks here.
//! The statusline and the language server use `Document::language`.

use crate::core::indent::{LineIndent, indent_unit};
use crate::core::position::line_end_char;

use super::Editor;
use super::document::Document;
use super::language::indent_rules;

impl Document {
    /// The language of the char at `pos`: the embedded one, or else
    /// `language()`.
    pub fn language_at(&self, pos: usize) -> Option<&'static str> {
        (self.syntax.as_ref())
            .and_then(|s| s.embedded_language(&self.text, pos))
            .or_else(|| self.language())
    }

    /// The language of `line`: that of its first non-blank char, or of its
    /// start when the line is blank.
    pub fn line_language(&self, line: usize) -> Option<&'static str> {
        self.language_at(self.line_probe(line))
    }

    /// The char that gives the language of `line`.
    pub(crate) fn line_probe(&self, line: usize) -> usize {
        let start = self.text.line_to_char(line);
        let blanks = (self.text.line(line).chars())
            .take_while(|&c| c == ' ' || c == '\t')
            .count();
        let first = start + blanks;
        let blank = first >= line_end_char(&self.text, line);
        if blank { start } else { first }
    }

    /// The language that a cursor at `pos` types in: that of the char
    /// before it on the same line.
    pub fn language_before(&self, pos: usize) -> Option<&'static str> {
        self.language_at(self.typed_probe(pos))
    }

    /// The char that gives the language a cursor at `pos` types in.
    pub(crate) fn typed_probe(&self, pos: usize) -> usize {
        let pos = pos.min(self.text.len_chars());
        let start = self.text.line_to_char(self.text.char_to_line(pos));
        if pos > start { pos - 1 } else { pos }
    }
}

impl Editor {
    /// The indent rules and the indent unit of `language` in `doc`. The
    /// `.editorconfig` and the indent that the file has win over the
    /// default of the language.
    pub fn indent_style(&self, doc: &Document, language: Option<&str>) -> LineIndent {
        let options = &self.config.options;
        let tab = doc.effective_indent_width_for(options, language);
        LineIndent {
            rules: indent_rules(language),
            unit: indent_unit(doc.effective_expand_tab_for(options, language), tab),
            tab,
        }
    }

    /// The `indent_style` of the language of `line`.
    pub fn line_indent(&self, doc: &Document, line: usize) -> LineIndent {
        self.indent_style(doc, doc.line_language(line))
    }
}
