//! The indent of lines and of new lines, for `=`, `o`, `O` and `<CR>`.
//!
//! It joins two sources. The indent query of the language reads the syntax
//! tree (`syntax::indent`). The bracket rules (`core::indent`) answer for a
//! line in a syntax error and for a language without a query.

use std::collections::BTreeMap;

use ropey::Rope;

use crate::core::changeset::{ChangeSet, Edit};
use crate::core::indent::{self, Hint};
use crate::core::position::line_end_char;
use crate::editor::Editor;
use crate::editor::document::Document;

/// Languages where the indent is a part of the syntax or of the text. No
/// engine can find it again, so `=` leaves lines in them unchanged.
const SIGNIFICANT: [&str; 3] = ["python", "yaml", "markdown"];

/// The edits that reindent `lines` of the current document, or the message
/// that says why `=` cannot indent them. Each line indents by its own
/// language.
///
/// # Errors
///
/// The message to show when `=` can indent none of the lines.
pub fn reindent(editor: &Editor, lines: &[usize]) -> Result<Vec<Edit>, String> {
    let doc = editor.current().1;
    let mut able = Vec::new();
    let mut refused = None;
    for &line in lines {
        match refusal(doc, line) {
            Some(language) => refused = refused.or(Some(language)),
            None => able.push(line),
        }
    }
    if able.is_empty()
        && let Some(language) = refused
    {
        return Err(format!(
            "`=` cannot indent {language} without a language server"
        ));
    }
    let range = lines.first().map_or(0, |&l| l)..lines.last().map_or(0, |&l| l + 1);
    let tree = doc.syntax.as_ref().map(|s| s.indents(&doc.text, range));
    let hint = |line| tree.as_ref().and_then(|t| t.hint(&doc.text, line));
    let style = |line| editor.line_indent(doc, line);
    Ok(indent::reindent_edits(&doc.text, &able, style, &hint))
}

/// The language that stops `=` on `line`, if one does: a language in
/// `SIGNIFICANT`, or HTML without a syntax tree (the bracket rules do not
/// know tags) or inside Markdown.
fn refusal(doc: &Document, line: usize) -> Option<&'static str> {
    let language = doc.line_language(line)?;
    let fragile_html =
        language == "html" && (doc.syntax.is_none() || doc.language() == Some("markdown"));
    (SIGNIFICANT.contains(&language) || fragile_html).then_some(language)
}

/// The indent that the syntax tree gives a new line that starts at char
/// `at`: the rest of the line moves to it. `None` if the tree cannot say.
pub fn after_break(doc: &Document, at: usize, unit: &str) -> Option<String> {
    let rest = line_end_char(&doc.text, doc.text.char_to_line(at));
    let blank = doc.text.slice(at..rest).chars().all(char::is_whitespace);
    // A blank line has no token. A name stands in for the text to come.
    let insert = if blank { "\nx" } else { "\n" };
    let line = doc.text.char_to_line(at);
    let pos = doc.typed_probe(at);
    let (anchored, indent) = probe(doc, at, insert, line + 1, pos, unit)?;
    // Column 0 is right after a long statement. In other cases the file
    // can be a fragment, so the rules keep its indent.
    let closes = || {
        doc.syntax
            .as_ref()
            .is_some_and(|s| s.continues_statement(&doc.text, line, pos))
    };
    (anchored || closes()).then_some(indent)
}

/// As `after_break`, for a new line above `line`.
pub fn above(doc: &Document, line: usize, unit: &str) -> Option<String> {
    let at = doc.text.line_to_char(line);
    let (anchored, indent) = probe(doc, at, "x\n", line, doc.line_probe(line), unit)?;
    anchored.then_some(indent)
}

/// Whether `line` counts from another line, and its indent, after an insert
/// of `insert` at `at`. `pos` gives the layer.
fn probe(
    doc: &Document,
    at: usize,
    insert: &str,
    line: usize,
    pos: usize,
    unit: &str,
) -> Option<(bool, String)> {
    let syntax = doc.syntax.as_ref()?;
    let cs = ChangeSet::insert(doc.text.len_chars(), at, insert);
    let mut new: Rope = doc.text.clone();
    new.insert(at, insert);
    let probed = syntax.probe(&cs, &doc.text, &new, line, pos)?;
    let (anchored, hint) = probed.new_line(&new, line)?;
    if !matches!(hint, Hint::Level { .. }) {
        return None;
    }
    let indent = indent::hinted_indent(&new, line, hint, unit, &BTreeMap::new());
    Some((anchored, indent))
}
