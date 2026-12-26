//! Bracket pairs: the partner of a bracket, and the scan for it.
//!
//! All scans use one rule, `unmatched`: walk away from the start, and skip
//! each pair that is complete on the way. The first bracket that is left
//! over is the partner.
//!
//! ```text
//! ( a ( b ) c )
//! ^   ------- ^    from the first (, skip ( b ) and stop at the last )
//! ```
//!
//! The scans read chars only. They do not know strings or comments, as `%`
//! in vi.

use ropey::Rope;

/// The closing char of an opening bracket.
pub fn closer(open: char) -> Option<char> {
    match open {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}

/// The opening char of a closing bracket.
pub fn opener(close: char) -> Option<char> {
    match close {
        ')' => Some('('),
        ']' => Some('['),
        '}' => Some('{'),
        _ => None,
    }
}

/// The index in `chars` of the first `wanted` that has no `partner` before
/// it in `chars`.
///
/// To look for a closing bracket, give the chars after the start, and the
/// opening bracket as `partner`. To look for an opening bracket, give the
/// chars before the start in reverse, and the closing bracket as `partner`.
pub fn unmatched(chars: impl Iterator<Item = char>, wanted: char, partner: char) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in chars.enumerate() {
        if c == partner {
            depth += 1;
        } else if c == wanted {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
    }
    None
}

/// The unmatched `open` before `pos`.
pub fn find_open(text: &Rope, pos: usize, open: char, close: char) -> Option<usize> {
    let before = text.chars_at(pos).reversed();
    unmatched(before, open, close).map(|i| pos - 1 - i)
}

/// The `close` that matches the `open` at `at`.
pub fn find_close(text: &Rope, at: usize, open: char, close: char) -> Option<usize> {
    let after = text.chars_at(at + 1);
    unmatched(after, close, open).map(|i| at + 1 + i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scans_skip_complete_pairs() {
        let text = Rope::from_str("(a(b)c)");
        assert_eq!(find_close(&text, 0, '(', ')'), Some(6));
        assert_eq!(find_close(&text, 2, '(', ')'), Some(4));
        assert_eq!(find_open(&text, 6, '(', ')'), Some(0));
        assert_eq!(find_open(&text, 4, '(', ')'), Some(2));
    }

    #[test]
    fn a_bracket_can_have_no_partner() {
        let text = Rope::from_str(")(()(");
        assert_eq!(find_close(&text, 1, '(', ')'), None);
        assert_eq!(find_close(&text, 4, '(', ')'), None, "the end of the text");
        assert_eq!(find_open(&text, 1, '(', ')'), None);
        assert_eq!(find_open(&text, 0, '(', ')'), None, "the start of the text");
    }

    #[test]
    fn other_kinds_of_brackets_are_text() {
        let text = Rope::from_str("([)]");
        assert_eq!(find_close(&text, 0, '(', ')'), Some(2));
        assert_eq!(find_close(&text, 1, '[', ']'), Some(3));
    }
}
