//! Character classes for word motions (`w`, `b`, `e` and the `W` forms).
//!
//! Vi splits text into words by class. A small word (`w`) is a run of
//! `Word` chars or a run of `Punct` chars. A big word (`W`) is a run of
//! chars that are not whitespace, so `big_word` puts `Punct` chars in the
//! `Word` class.
//!
//! `is_word` and `is_blank` are the char tests that the rest of vibi uses.

use ropey::Rope;

/// The class of a char, for word motions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharClass {
    /// A space or a tab.
    Space,
    /// A line ending: `\n` or `\r`.
    Eol,
    /// A letter, a digit or `_`. For big words, also punctuation.
    Word,
    /// Punctuation and symbols, for small words only.
    Punct,
}

/// The class of `c`. If `big_word` is true, punctuation is `Word`.
pub fn char_class(c: char, big_word: bool) -> CharClass {
    match c {
        '\n' | '\r' => CharClass::Eol,
        c if c.is_whitespace() => CharClass::Space,
        c if big_word || is_word(c) => CharClass::Word,
        _ => CharClass::Punct,
    }
}

/// The start of the run of chars that have the class of the char at `pos`.
/// The run does not go before `floor`.
pub fn run_start(text: &Rope, pos: usize, floor: usize, big_word: bool) -> usize {
    let class = char_class(text.char(pos), big_word);
    let mut start = pos;
    while start > floor && char_class(text.char(start - 1), big_word) == class {
        start -= 1;
    }
    start
}

/// The end of the run of chars that have the class of the char at `pos`: the
/// index after its last char. The run does not go past `limit`.
pub fn run_end(text: &Rope, pos: usize, limit: usize, big_word: bool) -> usize {
    let class = char_class(text.char(pos), big_word);
    let mut end = pos + 1;
    while end < limit && char_class(text.char(end), big_word) == class {
        end += 1;
    }
    end
}

/// True for a char of a small word: a letter, a digit or `_`.
pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// True for a space or a tab: the chars of an indent. Other white space, for
/// example a no-break space, is text.
pub fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_for_small_word() {
        assert_eq!(char_class('a', false), CharClass::Word);
        assert_eq!(char_class('_', false), CharClass::Word);
        assert_eq!(char_class('9', false), CharClass::Word);
        assert_eq!(char_class('é', false), CharClass::Word);
        assert_eq!(char_class('.', false), CharClass::Punct);
        assert_eq!(char_class(' ', false), CharClass::Space);
        assert_eq!(char_class('\t', false), CharClass::Space);
        assert_eq!(char_class('\n', false), CharClass::Eol);
    }

    #[test]
    fn big_word_merges_word_and_punct() {
        assert_eq!(char_class('.', true), CharClass::Word);
        assert_eq!(char_class('a', true), CharClass::Word);
        assert_eq!(char_class(' ', true), CharClass::Space);
    }
    #[test]
    fn a_run_has_one_class_and_stops_at_its_limits() {
        let text = Rope::from_str("ab_1..x y");
        assert_eq!(
            (run_start(&text, 2, 0, false), run_end(&text, 2, 9, false)),
            (0, 4)
        );
        assert_eq!(
            (run_start(&text, 5, 0, false), run_end(&text, 5, 9, false)),
            (4, 6)
        );
        assert_eq!(
            (run_start(&text, 5, 0, true), run_end(&text, 5, 9, true)),
            (0, 7)
        );
        assert_eq!(
            (run_start(&text, 2, 1, false), run_end(&text, 2, 3, false)),
            (1, 3)
        );
    }
}
