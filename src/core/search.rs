//! Regex search: find a pattern in the rope, one line at a time.
//!
//! `Pattern::new` compiles a search string with the vi additions from
//! ADR 0006: `\<` and `\>` are word boundaries, `\c` and `\C` force the
//! case, and without them a pattern with no upper-case letter ignores
//! case (smartcase).
//!
//! `find` returns the first match after (or before) a position, and wraps
//! around the end of the text if `wrap` is true. The result tells the
//! caller if it wrapped, for the "search hit BOTTOM" message.

use std::ops::Range;

use regex::Regex;
use ropey::Rope;

use super::position::line_text;

/// A compiled search pattern.
#[derive(Debug, Clone)]
pub struct Pattern {
    regex: Regex,
    source: String,
}

impl Pattern {
    /// Compile `source`. See the module doc for the syntax.
    ///
    /// # Errors
    ///
    /// Returns `E383` with the source if the pattern is not valid.
    pub fn new(source: &str) -> Result<Pattern, String> {
        let (body, forced) = strip_case_flags(source);
        let ignore_case = forced.unwrap_or_else(|| !has_upper_case(&body));
        let translated = translate(&body);
        let full = if ignore_case {
            format!("(?i){translated}")
        } else {
            translated
        };
        Regex::new(&full)
            .map(|regex| Pattern {
                regex,
                source: source.to_string(),
            })
            .map_err(|_| format!("E383: Invalid search string: {source}"))
    }

    /// A case-sensitive pattern for `text` itself: no char of it is special.
    ///
    /// # Errors
    ///
    /// Returns `E383` if `text` is too long for a regex.
    pub fn literal(text: &str) -> Result<Pattern, String> {
        Pattern::new(&format!("{}\\C", regex::escape(text)))
    }

    /// The same as `literal`, but `word` matches only as a whole word.
    ///
    /// # Errors
    ///
    /// Returns `E383` if `word` is too long for a regex.
    pub fn whole_word(word: &str) -> Result<Pattern, String> {
        Pattern::new(&format!("\\<{}\\>\\C", regex::escape(word)))
    }

    /// The pattern as the user typed it.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The compiled regex, for captures in `:s`.
    pub fn regex(&self) -> &Regex {
        &self.regex
    }
}

/// Remove `\c` and `\C`. Return the rest and the forced case: `Some(true)`
/// to ignore case, `Some(false)` to match case.
fn strip_case_flags(source: &str) -> (String, Option<bool>) {
    let mut out = String::with_capacity(source.len());
    let mut forced = None;
    let mut chars = source.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('c') => forced = Some(true),
            Some('C') => forced = Some(false),
            Some(next) => {
                out.push('\\');
                out.push(next);
            }
            None => out.push('\\'),
        }
    }
    (out, forced)
}

/// True if `s` has an upper-case letter outside an escape (`\S` does not
/// count).
fn has_upper_case(s: &str) -> bool {
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if c.is_uppercase() {
            return true;
        }
    }
    false
}

/// Translate the vi escapes `\<` and `\>` to `\b`.
fn translate(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('<' | '>') => out.push_str("\\b"),
            Some(next) => {
                out.push('\\');
                out.push(next);
            }
            None => out.push_str("\\\\"),
        }
    }
    out
}

/// One match, as char indices, and whether the search wrapped to find it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    /// The first char of the match.
    pub start: usize,
    /// The char after the match.
    pub end: usize,
    /// True if the search went past the end (or start) of the text.
    pub wrapped: bool,
}

/// The matches of `pattern` in `line`, as absolute `(start, end)` char
/// indices, in order. The line ending is not part of the searched text.
pub fn matches_in_line(text: &Rope, line: usize, pattern: &Pattern) -> Vec<(usize, usize)> {
    if line >= text.len_lines() {
        return Vec::new();
    }
    let line_start = text.line_to_char(line);
    let content = line_text(text, line);
    let char_index = |byte: usize| line_start + content[..byte].chars().count();
    pattern
        .regex
        .find_iter(&content)
        .map(|m| (char_index(m.start()), char_index(m.end())))
        .collect()
}

/// The first match of `pattern` that starts after `from` (`forward`) or
/// before it. With `wrap`, continue from the other end of the text.
pub fn find(
    text: &Rope,
    pattern: &Pattern,
    from: usize,
    forward: bool,
    wrap: bool,
) -> Option<Match> {
    let from = from.min(text.len_chars());
    let here = text.char_to_line(from);
    // The line `here` is in both parts: `from` divides it.
    let before = 0..here + 1;
    let after = here..text.len_lines();
    let hit = |wrapped| {
        move |(start, end)| Match {
            start,
            end,
            wrapped,
        }
    };
    let near = if forward {
        first_match(text, pattern, after.clone(), |start| start > from)
    } else {
        last_match(text, pattern, before.clone(), |start| start < from)
    };
    if near.is_some() || !wrap {
        return near.map(hit(false));
    }
    let around = if forward {
        first_match(text, pattern, before, |start| start <= from)
    } else {
        last_match(text, pattern, after, |start| start >= from)
    };
    around.map(hit(true))
}

/// The first match in `lines` with a start that `accepts` is true for.
fn first_match(
    text: &Rope,
    pattern: &Pattern,
    mut lines: Range<usize>,
    accepts: impl Fn(usize) -> bool,
) -> Option<(usize, usize)> {
    lines.find_map(|line| {
        let mut matches = matches_in_line(text, line, pattern).into_iter();
        matches.find(|&(start, _)| accepts(start))
    })
}

/// The last match in `lines` with a start that `accepts` is true for.
fn last_match(
    text: &Rope,
    pattern: &Pattern,
    lines: Range<usize>,
    accepts: impl Fn(usize) -> bool,
) -> Option<(usize, usize)> {
    lines.rev().find_map(|line| {
        let mut matches = matches_in_line(text, line, pattern).into_iter();
        matches.rfind(|&(start, _)| accepts(start))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Pattern {
        Pattern::new(s).expect("valid pattern")
    }

    #[test]
    fn a_literal_pattern_has_no_special_chars() {
        let text = Rope::from_str(r"a.b\c A.B\C axb");
        let literal = Pattern::literal(r"a.b\c").expect("valid pattern");
        assert_eq!(matches_in_line(&text, 0, &literal), vec![(0, 5)]);
    }

    #[test]
    fn a_whole_word_pattern_matches_no_part_of_a_word() {
        let text = Rope::from_str("foo food Foo foo");
        let word = Pattern::whole_word("foo").expect("valid pattern");
        assert_eq!(word.source(), r"\<foo\>\C", "what * puts in the / register");
        assert_eq!(matches_in_line(&text, 0, &word), vec![(0, 3), (13, 16)]);
    }

    #[test]
    fn matches_in_line_uses_char_indices() {
        let text = Rope::from_str("日x日x\nx");
        assert_eq!(matches_in_line(&text, 0, &p("x")), vec![(1, 2), (3, 4)]);
        assert_eq!(matches_in_line(&text, 1, &p("x")), vec![(5, 6)]);
    }

    #[test]
    fn find_forward_backward_and_wrap() {
        let text = Rope::from_str("ab ab\nab");
        assert_eq!(
            find(&text, &p("ab"), 0, true, false),
            Some(Match {
                start: 3,
                end: 5,
                wrapped: false
            })
        );
        assert_eq!(find(&text, &p("ab"), 6, true, false), None);
        assert_eq!(
            find(&text, &p("ab"), 6, true, true).map(|m| (m.start, m.wrapped)),
            Some((0, true))
        );
        assert_eq!(
            find(&text, &p("ab"), 3, false, false).map(|m| m.start),
            Some(0)
        );
        assert_eq!(
            find(&text, &p("ab"), 0, false, true).map(|m| (m.start, m.wrapped)),
            Some((6, true))
        );
        assert_eq!(find(&text, &p("zz"), 0, true, true), None);
        assert_eq!(find(&Rope::new(), &p("a"), 0, true, true), None);
    }

    #[test]
    fn vi_additions() {
        let text = Rope::from_str("foobar foo Foo");
        assert_eq!(
            matches_in_line(&text, 0, &p("\\<foo\\>")),
            vec![(7, 10), (11, 14)]
        );
        assert_eq!(matches_in_line(&text, 0, &p("\\<foo\\>\\C")), vec![(7, 10)]);
        assert_eq!(matches_in_line(&text, 0, &p("Foo")), vec![(11, 14)]);
        assert_eq!(matches_in_line(&text, 0, &p("\\cFOO")).len(), 3);
        assert_eq!(matches_in_line(&text, 0, &p("o$")), vec![(13, 14)]);
        assert!(Pattern::new("a(").is_err());
    }
}
