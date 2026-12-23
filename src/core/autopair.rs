//! Auto pairs: what typing a bracket or a quote does in insert mode.
//!
//! ```text
//! typed  before        after         rule
//! (      foo|          foo(|)        open the pair
//! )      foo(a|)       foo(a)|       jump after the closing char
//! )      foo(a| b)     foo(a b)|     jump over the text, too
//! "      foo|          foo"|"        quote: pair
//! "      foo"bar|"     foo"bar"|     quote inside a string: jump
//! "      "foo\|"       "foo\"|"      after a backslash: plain
//! '      don|          don'|         apostrophe after a word: plain
//! ```
//!
//! A char after a backslash is text: it makes no pair, and it is not
//! counted as a bracket or a quote. Only the line of the cursor counts. An opening char makes a pair only
//! if the next char is the end of the line, a blank or a closing bracket,
//! so `(` before a word stays a single `(`. A closing char jumps only if
//! an unmatched opening char is before the cursor on the line, and an
//! unmatched closing char is after it.

use ropey::Rope;

use super::chars::is_word;
use super::position::{char_to_pos, line_bounds};

/// What a typed char does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// Insert the char only.
    Plain,
    /// Insert the char and this closing char after it; the cursor stays
    /// between them.
    Pair(char),
    /// Insert nothing; move the cursor this many chars right.
    Jump(usize),
}

/// The closing char of an opening bracket.
fn closer(open: char) -> Option<char> {
    Some(match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        _ => return None,
    })
}

/// The opening char of a closing bracket.
fn opener(close: char) -> Option<char> {
    Some(match close {
        ')' => '(',
        ']' => '[',
        '}' => '{',
        _ => return None,
    })
}

fn is_quote(c: char) -> bool {
    matches!(c, '"' | '\'' | '`')
}

/// The line of the cursor: its chars, where the cursor is, and which chars
/// a backslash escapes. An escaped char is text, not a bracket or a quote.
struct Line {
    chars: Vec<char>,
    at: usize,
    escaped: Vec<bool>,
}

impl Line {
    fn new(text: &Rope, pos: usize) -> Self {
        let cursor = char_to_pos(text, pos);
        let chars: Vec<char> = text.slice(line_bounds(text, cursor.line)).chars().collect();
        let mut run = 0;
        let escaped = (0..=chars.len())
            .map(|i| {
                let odd = run % 2 == 1;
                run = if chars.get(i) == Some(&'\\') {
                    run + 1
                } else {
                    0
                };
                odd
            })
            .collect();
        Self {
            at: cursor.col,
            chars,
            escaped,
        }
    }

    /// The chars before the cursor, nearest first, with their escape flag.
    fn before(&self) -> impl Iterator<Item = (char, bool)> + '_ {
        (0..self.at).rev().map(|i| (self.chars[i], self.escaped[i]))
    }

    /// The chars from the cursor on, with their escape flag.
    fn after(&self) -> impl Iterator<Item = (char, bool)> + '_ {
        (self.at..self.chars.len()).map(|i| (self.chars[i], self.escaped[i]))
    }

    /// The char before the cursor.
    fn prev(&self) -> Option<char> {
        self.at.checked_sub(1).map(|i| self.chars[i])
    }

    /// The char after the cursor.
    fn next(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }
}

/// True if `next` (the char after the cursor) lets an opening char make a
/// pair: the end of the line, a blank or a closing bracket.
fn pair_allowed(next: Option<char>) -> bool {
    next.is_none_or(|c| c.is_whitespace() || opener(c).is_some())
}

/// What typing `c` at `pos` does. A char after a backslash is plain, so
/// `\(`, `\)` and `\"` are text.
pub fn decide(text: &Rope, pos: usize, c: char) -> Act {
    let line = Line::new(text, pos);
    if line.escaped[line.at] {
        return Act::Plain;
    }
    if let Some(open) = opener(c) {
        return jump_closer(&line, open, c);
    }
    if let Some(close) = closer(c) {
        return if pair_allowed(line.next()) {
            Act::Pair(close)
        } else {
            Act::Plain
        };
    }
    if is_quote(c) {
        return quote(&line, c);
    }
    Act::Plain
}

/// `c` closes `open`: jump if the pair is open on this line.
fn jump_closer(line: &Line, open: char, c: char) -> Act {
    let mut depth = 0usize;
    let mut opened = false;
    for (b, escaped) in line.before() {
        if escaped {
            continue;
        }
        if b == c {
            depth += 1;
        } else if b == open {
            if depth == 0 {
                opened = true;
                break;
            }
            depth -= 1;
        }
    }
    if !opened {
        return Act::Plain;
    }
    depth = 0;
    for (i, (a, escaped)) in line.after().enumerate() {
        if escaped {
            continue;
        }
        if a == open {
            depth += 1;
        } else if a == c {
            if depth == 0 {
                return Act::Jump(i + 1);
            }
            depth -= 1;
        }
    }
    Act::Plain
}

fn quote(line: &Line, q: char) -> Act {
    let inside = line.before().filter(|&(c, e)| c == q && !e).count() % 2 == 1;
    if inside && let Some(i) = line.after().position(|(a, e)| a == q && !e) {
        return Act::Jump(i + 1);
    }
    let prev = line.prev();
    // A `'` after a word is an apostrophe; after `<` or `&` it starts a
    // Rust lifetime.
    let apostrophe = q == '\'' && (prev.is_some_and(is_word) || matches!(prev, Some('<' | '&')));
    if apostrophe || prev == Some(q) || !pair_allowed(line.next()) {
        return Act::Plain;
    }
    Act::Pair(q)
}

/// True if the cursor is between an empty pair, `(|)` or `"|"`: the
/// chars before and after the cursor match. `<BS>` deletes both. An
/// escaped opening char, as in `\(|)`, is not a pair.
pub fn between_pair(text: &Rope, pos: usize) -> bool {
    let line = Line::new(text, pos);
    let Some((o, escaped)) = line.before().next() else {
        return false;
    };
    !escaped
        && line
            .next()
            .is_some_and(|c| closer(o) == Some(c) || (is_quote(o) && o == c))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` has `|` at the cursor.
    fn act(text: &str, c: char) -> Act {
        let pos = text.chars().position(|x| x == '|').expect("a cursor");
        decide(&Rope::from_str(&text.replace('|', "")), pos, c)
    }

    #[test]
    fn opening_chars_make_pairs() {
        assert_eq!(act("foo|", '('), Act::Pair(')'));
        assert_eq!(act("foo|", '['), Act::Pair(']'));
        assert_eq!(act("foo|", '{'), Act::Pair('}'));
        assert_eq!(act("foo|", '"'), Act::Pair('"'));
        assert_eq!(act("foo |", '\''), Act::Pair('\''));
        assert_eq!(act("(|)", '('), Act::Pair(')'));
        assert_eq!(act("|", '('), Act::Pair(')'));
    }

    #[test]
    fn no_pair_before_a_word() {
        assert_eq!(act("|foo", '('), Act::Plain);
        assert_eq!(act("|foo", '"'), Act::Plain);
    }

    #[test]
    fn closing_char_jumps_over_the_text() {
        assert_eq!(act("foo(|)", ')'), Act::Jump(1));
        assert_eq!(act("foo(a| b)", ')'), Act::Jump(3));
        assert_eq!(act("f(a, g(b|), c)", ')'), Act::Jump(1));
        assert_eq!(act("f(a, g(b)|, c)", ')'), Act::Jump(4));
    }

    #[test]
    fn closing_char_without_an_open_pair_is_plain() {
        assert_eq!(act("a|)", ')'), Act::Plain);
        assert_eq!(act("(a)|", ')'), Act::Plain);
        assert_eq!(act("(a|", ')'), Act::Plain);
    }

    #[test]
    fn quote_inside_a_string_jumps() {
        assert_eq!(act("foo\"bar| test\"", '"'), Act::Jump(6));
        assert_eq!(act("foo\"|\"", '"'), Act::Jump(1));
        assert_eq!(act("x = 'ab|'", '\''), Act::Jump(1));
    }

    #[test]
    fn escaped_chars_are_plain() {
        assert_eq!(act("\"foo\\| \"", '"'), Act::Plain);
        assert_eq!(act("'foo\\| '", '\''), Act::Plain);
        assert_eq!(act("\"foo\\\\| \"", '"'), Act::Jump(2));
        assert_eq!(act("foo \\|", '"'), Act::Plain);
        assert_eq!(act("foo \\|", '('), Act::Plain);
        assert_eq!(act("(a\\|)", ')'), Act::Plain);
        assert_eq!(act("(a\\|", '['), Act::Plain);
    }

    #[test]
    fn escaped_chars_do_not_count() {
        // `\)` is text, so the jump goes to the last `)`.
        assert_eq!(act("(a| \\) )", ')'), Act::Jump(5));
        // `\(` does not open a pair.
        assert_eq!(act("\\(a|)", ')'), Act::Plain);
        // `\"` is not a closing quote.
        assert_eq!(act("\"a| \\\" b\"", '"'), Act::Jump(6));
        assert!(!between_pair(&Rope::from_str("\\()"), 2));
    }

    #[test]
    fn apostrophes_and_lifetimes_are_plain() {
        assert_eq!(act("don|", '\''), Act::Plain);
        assert_eq!(act("fn f<|", '\''), Act::Plain);
        assert_eq!(act("x: &|", '\''), Act::Plain);
        assert_eq!(act("\"\"|", '"'), Act::Plain);
    }

    #[test]
    fn backspace_between_a_pair() {
        let at = |s: &str| {
            let pos = s.chars().position(|x| x == '|').expect("a cursor");
            between_pair(&Rope::from_str(&s.replace('|', "")), pos)
        };
        assert!(at("(|)") && at("a\"|\"") && at("[|]"));
        assert!(!at("(|x)") && !at("(|") && !at("|)"));
    }
}
