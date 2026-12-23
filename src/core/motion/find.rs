//! Find motions: `f t F T`, the repeats `;` and `,`, and `%`.

use ropey::Rope;

use super::{CharSearch, MotionKind, MotionResult};
use crate::core::bracket::{closer, find_close, find_open, opener};
use crate::core::position::{last_line, line_end_char};

/// `f t F T`: the `n`-th match of `search.ch` on the current line.
///
/// `skip_adjacent` is for `;` and `,` after `t` and `T`: then a match right
/// next to the cursor is skipped. Without this rule, `;` after `t` does
/// not move.
///
/// Forward searches are inclusive. Backward searches are exclusive, as in vi.
pub fn find_char(
    text: &Rope,
    pos: usize,
    search: CharSearch,
    n: usize,
    skip_adjacent: bool,
) -> Option<MotionResult> {
    let line = text.char_to_line(pos);
    let skip = usize::from(search.till && skip_adjacent);
    let till = usize::from(search.till);
    let (target, kind) = if search.forward {
        let candidates = (pos + 1 + skip)..line_end_char(text, line);
        let hit = candidates
            .filter(|&i| text.char(i) == search.ch)
            .nth(n - 1)?;
        (hit - till, MotionKind::Inclusive)
    } else {
        let start = text.line_to_char(line);
        let candidates = (start..pos.saturating_sub(skip)).rev();
        let hit = candidates
            .filter(|&i| text.char(i) == search.ch)
            .nth(n - 1)?;
        (hit + till, MotionKind::Exclusive)
    };
    Some(MotionResult {
        pos: target,
        kind,
        want_col: None,
    })
}

/// `;` (or `,` if `reverse`): repeat the last character search.
pub fn repeat_find(
    text: &Rope,
    pos: usize,
    last: CharSearch,
    reverse: bool,
    n: usize,
) -> Option<MotionResult> {
    let search = CharSearch {
        forward: last.forward != reverse,
        ..last
    };
    find_char(text, pos, search, n, true)
}

/// `%`. Without a count: find the first bracket at or after the cursor on
/// the line, then go to its match. With a count N (1 to 100): go to the
/// line at N percent of the file.
pub fn match_pair(text: &Rope, pos: usize, count: Option<usize>) -> Option<MotionResult> {
    if let Some(percent) = count {
        return percent_line(text, percent);
    }
    let line_end = line_end_char(text, text.char_to_line(pos));
    let is_bracket = |c: char| closer(c).or(opener(c)).is_some();
    let at = (pos..line_end).find(|&i| is_bracket(text.char(i)))?;
    Some(MotionResult {
        pos: bracket_match(text, at)?,
        kind: MotionKind::Inclusive,
        want_col: None,
    })
}

/// The position of the bracket matching the bracket directly at `pos`, or
/// `None` if `pos` is not on a bracket or has no match. Nested pairs of the
/// same kind are skipped.
pub fn bracket_match(text: &Rope, pos: usize) -> Option<usize> {
    let bracket = text.get_char(pos)?;
    if let Some(close) = closer(bracket) {
        find_close(text, pos, bracket, close)
    } else {
        find_open(text, pos, opener(bracket)?, bracket)
    }
}

/// `N%`: the first non-blank char of the line at N percent of the file.
fn percent_line(text: &Rope, percent: usize) -> Option<MotionResult> {
    if percent == 0 || percent > 100 {
        return None;
    }
    let lines = last_line(text) + 1;
    let number = (percent * lines).div_ceil(100);
    Some(super::line::goto_line(text, number))
}
