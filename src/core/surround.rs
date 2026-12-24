//! Surround: the delimiters that a char stands for, and the delimiters
//! around a position.
//!
//! | Char | Add | Find |
//! |---|---|---|
//! | `)` `b` | `(` … `)` | the innermost `( )` pair |
//! | `(` | `( ` … ` )` | the innermost `( )` pair and the white space inside it |
//! | `]` `r`, `[` | as `)`, `(` | `[ ]` |
//! | `}` `B`, `{` | as `)`, `(` | `{ }` |
//! | `>` `a`, `<` | as `)`, `(` | `< >` |
//! | `t` | a tag from a prompt | the innermost tag pair |
//! | `"` `'` `` ` `` | the quote on each side | the quotes around the position, on its line |
//! | other | the char on each side | nothing |
//!
//! An opening bracket adds inner spaces and also removes them, as in
//! vim-surround.

use std::ops::Range;

use ropey::Rope;

use crate::core::chars::is_blank;
use crate::core::textobject::{TextObject, select};

/// The delimiters around a text: the char ranges of the open and the close
/// delimiter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delimiters {
    /// The open delimiter, with the inner white space for `(` `[` `{` `<`.
    pub open: Range<usize>,
    /// The close delimiter, with the inner white space for `(` `[` `{` `<`.
    pub close: Range<usize>,
}

/// The open and close strings that `c` adds.
pub fn pair_for(c: char) -> (String, String) {
    let (open, close) = match c {
        '(' => ("( ", " )"),
        ')' | 'b' => ("(", ")"),
        '[' => ("[ ", " ]"),
        ']' | 'r' => ("[", "]"),
        '{' => ("{ ", " }"),
        '}' | 'B' => ("{", "}"),
        '<' => ("< ", " >"),
        '>' | 'a' => ("<", ">"),
        c => return (c.to_string(), c.to_string()),
    };
    (open.to_string(), close.to_string())
}

/// The open and close tags for the prompt text `tag`, for example
/// `div class="x"` → `<div class="x">` and `</div>`.
pub fn tag_pair(tag: &str) -> (String, String) {
    let tag = tag.trim().trim_start_matches('<').trim_end_matches('>');
    let name = tag.split_whitespace().next().unwrap_or("");
    (format!("<{tag}>"), format!("</{name}>"))
}

/// The text object that `c` finds, and true if `c` also takes the inner
/// white space.
fn object_for(c: char) -> Option<(TextObject, bool)> {
    let pair = |open, close| TextObject::Pair { open, close };
    Some(match c {
        '(' | ')' | 'b' => (pair('(', ')'), c == '('),
        '[' | ']' | 'r' => (pair('[', ']'), c == '['),
        '{' | '}' | 'B' => (pair('{', '}'), c == '{'),
        '<' | '>' | 'a' => (pair('<', '>'), c == '<'),
        '"' | '\'' | '`' => (TextObject::Quote(c), false),
        't' => (TextObject::Tag, false),
        _ => return None,
    })
}

/// The delimiters of kind `c` around `pos`, or `None` if there are none.
pub fn find_delimiters(text: &Rope, pos: usize, c: char) -> Option<Delimiters> {
    let (obj, spaces) = object_for(c)?;
    let inner = select(text, pos, obj, true, 1)?;
    let (open, close) = match obj {
        TextObject::Quote(_) => (inner.start - 1..inner.start, inner.end..inner.end + 1),
        TextObject::Tag => {
            let around = select(text, pos, obj, false, 1)?;
            (around.start..inner.start, inner.end..around.end)
        }
        _ => {
            let around = select(text, pos, obj, false, 1)?;
            (around.start..around.start + 1, around.end - 1..around.end)
        }
    };
    let mut found = Delimiters { open, close };
    if spaces {
        take_inner_spaces(text, &mut found);
    }
    Some(found)
}

/// Grow the delimiters over the blanks (not line breaks) inside them.
fn take_inner_spaces(text: &Rope, found: &mut Delimiters) {
    while found.open.end < found.close.start && is_blank(text.char(found.open.end)) {
        found.open.end += 1;
    }
    while found.close.start > found.open.end && is_blank(text.char(found.close.start - 1)) {
        found.close.start -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_bracket_adds_spaces() {
        assert_eq!(pair_for('('), ("( ".into(), " )".into()));
        assert_eq!(pair_for(')'), ("(".into(), ")".into()));
        assert_eq!(pair_for('*'), ("*".into(), "*".into()));
    }

    #[test]
    fn tag_pair_keeps_attributes() {
        assert_eq!(
            tag_pair("div class=\"x\""),
            ("<div class=\"x\">".into(), "</div>".into())
        );
    }

    #[test]
    fn finds_pairs_quotes_and_tags() {
        let text = Rope::from_str("f( ab ) \"q\" <b>t</b>");
        let paren = find_delimiters(&text, 3, '(').expect("pair");
        assert_eq!((paren.open, paren.close), (1..3, 5..7));
        let paren = find_delimiters(&text, 3, ')').expect("pair");
        assert_eq!((paren.open, paren.close), (1..2, 6..7));
        let quote = find_delimiters(&text, 9, '"').expect("quote");
        assert_eq!((quote.open, quote.close), (8..9, 10..11));
        let tag = find_delimiters(&text, 15, 't').expect("tag");
        assert_eq!((tag.open, tag.close), (12..15, 16..20));
    }
}
