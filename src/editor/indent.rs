//! `=` without a language server: the indent of the lines of a document.
//! It joins the rules of the language (`core::indent`) with the document.

use crate::core::changeset::Edit;
use crate::core::indent;
use crate::editor::document::Document;
use crate::editor::language::indent_rules;

/// Languages where the indent is a part of the syntax. The rules cannot
/// find it again, so `=` leaves these documents unchanged.
const SIGNIFICANT: [&str; 4] = ["python", "yaml", "markdown", "html"];

/// The edits that reindent `lines` of `doc`, or the message that says why
/// `=` cannot indent the document.
///
/// # Errors
///
/// The message to show, for a language in `SIGNIFICANT`.
pub fn reindent(
    doc: &Document,
    lines: &[usize],
    unit: &str,
    tab: usize,
) -> Result<Vec<Edit>, String> {
    if let Some(language) = doc.language().filter(|l| SIGNIFICANT.contains(l)) {
        return Err(format!(
            "`=` cannot indent {language} without a language server"
        ));
    }
    let rules = indent_rules(doc.language());
    Ok(indent::reindent_edits(&doc.text, lines, unit, tab, rules))
}
