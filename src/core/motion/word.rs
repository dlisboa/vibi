//! Word motions: `w b e` and the big-word forms `W B E`.
//!
//! A small word is a run of `Word` chars or a run of `Punct` chars. A big
//! word is a run of chars that are not blank (see `core::chars`). As in
//! vi, an empty line counts as a word for `w` and `b`, but not for `e`.
//!
//! "The end" of the text is the position after the last char of the last
//! visible line (`doc_end`). A final `\n` is after the end.

use ropey::Rope;

use crate::core::chars::{run_end, run_start};
use crate::core::position::{last_line, line_end_char};

/// `w`: the start of the next word. If there is no next word, the end of
/// the text, so that `dw` on the last word deletes it. `None` if the
/// cursor is already at the end.
pub fn start(text: &Rope, pos: usize, big: bool) -> Option<usize> {
    let end = doc_end(text);
    if pos >= end {
        return None;
    }
    let mut p = if text.char(pos).is_whitespace() {
        pos
    } else {
        run_end(text, pos, end, big)
    };
    loop {
        if p >= end {
            return Some(end);
        }
        match text.char(p) {
            '\n' if p + 1 < text.len_chars() && text.char(p + 1) == '\n' => return Some(p + 1),
            c if c.is_whitespace() => p += 1,
            _ => return Some(p),
        }
    }
}

/// `e`: the last char of the next word end. The cursor always moves by at
/// least one char. Blank chars and empty lines are skipped.
pub fn end(text: &Rope, pos: usize, big: bool) -> Option<usize> {
    let end = doc_end(text);
    let mut p = pos + 1;
    while p < end && text.char(p).is_whitespace() {
        p += 1;
    }
    (p < end).then(|| run_end(text, p, end, big) - 1)
}

/// `b`: the start of the previous word, or the previous empty line.
pub fn back(text: &Rope, pos: usize, big: bool) -> Option<usize> {
    let mut p = pos.min(text.len_chars()).checked_sub(1)?;
    loop {
        let c = text.char(p);
        if c == '\n' && (p == 0 || text.char(p - 1) == '\n') {
            return Some(p);
        }
        if !c.is_whitespace() {
            return Some(run_start(text, p, 0, big));
        }
        if p == 0 {
            return Some(0);
        }
        p -= 1;
    }
}

/// `ge`: the last char of the previous word. Empty lines count as words.
pub fn end_back(text: &Rope, pos: usize, big: bool) -> Option<usize> {
    let mut p = pos.min(text.len_chars());
    if text.get_char(p).is_some_and(|c| !c.is_whitespace()) {
        p = run_start(text, p, 0, big);
    }
    p = p.checked_sub(1)?;
    while p > 0
        && text.char(p).is_whitespace()
        && !(text.char(p) == '\n' && text.char(p - 1) == '\n')
    {
        p -= 1;
    }
    Some(p)
}

/// The position after the last char of the last visible line.
fn doc_end(text: &Rope) -> usize {
    line_end_char(text, last_line(text))
}
