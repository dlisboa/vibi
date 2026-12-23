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
use crate::editor::document::Document;
use crate::editor::language::indent_rules;

/// Languages where the indent is a part of the syntax or of the text. No
/// engine can find it again, so `=` leaves these documents unchanged.
const SIGNIFICANT: [&str; 3] = ["python", "yaml", "markdown"];

/// The edits that reindent `lines` of `doc`, or the message that says why
/// `=` cannot indent the document.
///
/// # Errors
///
/// The message to show: for a language in `SIGNIFICANT`, and for HTML
/// without a syntax tree, because the bracket rules do not know tags.
pub fn reindent(
    doc: &Document,
    lines: &[usize],
    unit: &str,
    tab: usize,
) -> Result<Vec<Edit>, String> {
    let language = doc.language();
    let range = lines.first().map_or(0, |&l| l)..lines.last().map_or(0, |&l| l + 1);
    let tree = doc
        .syntax
        .as_ref()
        .and_then(|s| s.indents(&doc.text, range));
    if let Some(l) =
        language.filter(|l| SIGNIFICANT.contains(l) || (*l == "html" && tree.is_none()))
    {
        return Err(format!("`=` cannot indent {l} without a language server"));
    }
    let hint = |line| tree.as_ref().and_then(|t| t.hint(&doc.text, line));
    let rules = indent_rules(language);
    Ok(indent::reindent_edits(
        &doc.text, lines, unit, tab, rules, &hint,
    ))
}

/// The indent that the syntax tree gives a new line that starts at char
/// `at`: the rest of the line moves to it. `None` if the tree cannot say.
pub fn after_break(doc: &Document, at: usize, unit: &str) -> Option<String> {
    let rest = line_end_char(&doc.text, doc.text.char_to_line(at));
    let blank = doc.text.slice(at..rest).chars().all(char::is_whitespace);
    // A blank line has no token. A name stands in for the text to come.
    let insert = if blank { "\nx" } else { "\n" };
    let line = doc.text.char_to_line(at);
    let (anchor, indent) = probe(doc, at, insert, line + 1, unit)?;
    // Column 0 is right after a long statement. In other cases the file
    // can be a fragment, so the rules keep its indent.
    let closes = || {
        doc.syntax
            .as_ref()
            .is_some_and(|s| s.continues_statement(&doc.text, line))
    };
    (anchor.is_some() || closes()).then_some(indent)
}

/// As `after_break`, for a new line above `line`.
pub fn above(doc: &Document, line: usize, unit: &str) -> Option<String> {
    let (anchor, indent) = probe(doc, doc.text.line_to_char(line), "x\n", line, unit)?;
    anchor.map(|_| indent)
}

/// The anchor and the indent of `line` after an insert of `insert` at `at`.
fn probe(
    doc: &Document,
    at: usize,
    insert: &str,
    line: usize,
    unit: &str,
) -> Option<(Option<usize>, String)> {
    let syntax = doc.syntax.as_ref()?;
    let cs = ChangeSet::insert(doc.text.len_chars(), at, insert);
    let mut new: Rope = doc.text.clone();
    new.insert(at, insert);
    let hint = syntax.probe(&cs, &doc.text, &new, line)?.hint(&new, line)?;
    let Hint::Level { anchor, .. } = hint else {
        return None;
    };
    let indent = indent::hinted_indent(&new, line, hint, unit, &BTreeMap::new());
    Some((anchor, indent))
}
