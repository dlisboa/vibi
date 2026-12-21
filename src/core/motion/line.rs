//! Line motions: `h l j k 0 ^ $ G gg`.

use ropey::Rope;

use super::{Motion, MotionKind, MotionResult, ViewInfo};
use crate::core::cursor::Cursor;
use crate::core::position::{clamp_normal, last_line, line_end_char, line_len_no_eol};
use crate::core::width::{char_col_at_display, display_col};
use crate::core::wrap::{WrapConfig, WrapRow, char_col_at_row_x, cursor_in_rows, wrap_line};

/// `h`: move left by up to `n` grapheme clusters. Never leave the line.
pub fn left(text: &Rope, pos: usize, n: usize) -> Option<usize> {
    let mut cur = pos;
    for _ in 0..n {
        let prev = crate::core::grapheme::prev_grapheme(text, cur);
        if prev == cur {
            break;
        }
        cur = prev;
    }
    (cur < pos).then_some(cur)
}

/// `l`: move right by up to `n` grapheme clusters. The result can be the
/// position of the line ending, so that `dl`/`x` at the last grapheme works.
pub fn right(text: &Rope, pos: usize, n: usize) -> Option<usize> {
    let mut cur = pos;
    for _ in 0..n {
        let next = crate::core::grapheme::next_grapheme(text, cur);
        if next == cur {
            break;
        }
        cur = next;
    }
    (cur > pos).then_some(cur)
}

/// `j` (`down`) or `k`: move `n` lines and keep the display column.
///
/// The display column comes from `cursor.want_col`, or from the current
/// position if `want_col` is `None`. The result stores it as `want_col`,
/// so that a short line on the way does not lose it.
pub fn vertical(
    text: &Rope,
    cursor: &Cursor,
    n: usize,
    down: bool,
    tab: usize,
) -> Option<MotionResult> {
    let pos = cursor.pos.min(text.len_chars());
    let line = text.char_to_line(pos).min(last_line(text));
    let target = if down {
        line.saturating_add(n).min(last_line(text))
    } else {
        line.saturating_sub(n)
    };
    if target == line {
        return None;
    }
    let want = cursor
        .want_col
        .unwrap_or_else(|| display_col(text, line, pos - text.line_to_char(line), tab));
    let col = char_col_at_display(text, target, want, tab);
    Some(MotionResult {
        pos: clamp_normal(text, text.line_to_char(target) + col),
        kind: MotionKind::Linewise,
        want_col: Some(want),
    })
}

/// `gj` (`down`) or `gk`: move `n` screen lines when `soft_wrap` is on,
/// else move by buffer line like `j`/`k`.
pub fn vertical_screen(
    text: &Rope,
    cursor: &Cursor,
    n: usize,
    down: bool,
    tab: usize,
    view: ViewInfo,
) -> Option<MotionResult> {
    if !view.soft_wrap || view.body_width == 0 {
        return vertical(text, cursor, n, down, tab);
    }
    let cfg = view.wrap_config(tab);
    let pos = cursor.pos.min(text.len_chars());
    let mut line = text.char_to_line(pos).min(last_line(text));
    let char_col = pos - text.line_to_char(line);
    let logical_col = display_col(text, line, char_col, tab);
    let mut rows = wrap_line(text, line, cfg);
    let (mut sub, cur_x) = cursor_in_rows(&rows, char_col, logical_col, view.body_width);
    let want_x = cursor.want_col.unwrap_or(cur_x);
    let last = last_line(text);
    let mut moved = false;
    for _ in 0..n {
        let Some((nl, ns, nr)) = step_screen_row(text, line, sub, &rows, down, cfg, last) else {
            break;
        };
        (line, sub) = (nl, ns);
        rows = nr.unwrap_or(rows);
        moved = true;
    }
    let target_col = moved.then(|| char_col_at_row_x(text, line, &rows, sub, want_x, tab))?;
    Some(MotionResult {
        pos: clamp_normal(text, text.line_to_char(line) + target_col),
        kind: MotionKind::Exclusive,
        want_col: Some(want_x),
    })
}

/// Move one visual row down or up, returning `(line, sub_row, new_rows)`.
fn step_screen_row(
    text: &Rope,
    line: usize,
    sub: usize,
    rows: &[WrapRow],
    down: bool,
    cfg: WrapConfig,
    last: usize,
) -> Option<(usize, usize, Option<Vec<WrapRow>>)> {
    if down {
        if sub + 1 < rows.len() {
            Some((line, sub + 1, None))
        } else if line < last {
            let next = wrap_line(text, line + 1, cfg);
            Some((line + 1, 0, Some(next)))
        } else {
            None
        }
    } else if sub > 0 {
        Some((line, sub - 1, None))
    } else if line > 0 {
        let prev = wrap_line(text, line - 1, cfg);
        let prev_sub = prev.len() - 1;
        Some((line - 1, prev_sub, Some(prev)))
    } else {
        None
    }
}

/// `0`: the first char of the line.
pub fn line_start(text: &Rope, pos: usize) -> usize {
    text.line_to_char(text.char_to_line(pos))
}

/// `^`: the first char of the line that is not a space or a tab. On a line
/// with only blanks, the last char.
pub fn first_non_blank_of(text: &Rope, pos: usize) -> usize {
    first_non_blank(text, text.char_to_line(pos))
}

/// The first non-blank char of `line`. See `first_non_blank_of`.
pub fn first_non_blank(text: &Rope, line: usize) -> usize {
    let start = text.line_to_char(line);
    let len = line_len_no_eol(text, line);
    let offset = text
        .line(line)
        .chars()
        .take(len)
        .position(|c| c != ' ' && c != '\t');
    clamp_normal(text, start + offset.unwrap_or(len))
}

/// `$`: the last char of the line `n - 1` lines below. Sets `want_col` to
/// `usize::MAX`, so that `j` and `k` then go to the end of each line.
pub fn line_end(text: &Rope, pos: usize, n: usize) -> MotionResult {
    let line = text
        .char_to_line(pos)
        .saturating_add(n - 1)
        .min(last_line(text));
    MotionResult {
        pos: clamp_normal(text, line_end_char(text, line)),
        kind: MotionKind::Inclusive,
        want_col: Some(usize::MAX),
    }
}

/// `G` and `gg`: the first non-blank char of line `number` (counted from
/// 1). A number past the end gives the last line.
pub fn goto_line(text: &Rope, number: usize) -> MotionResult {
    let line = number.saturating_sub(1).min(last_line(text));
    MotionResult {
        pos: first_non_blank(text, line),
        kind: MotionKind::Linewise,
        want_col: None,
    }
}

/// `H`, `M`, `L`: a line on the screen, then its first non-blank char.
/// `H` and `L` keep `scrolloff` lines from the edge, unless the edge is the
/// start or the end of the file. A count counts from the edge.
pub fn screen(text: &Rope, motion: Motion, n: usize, view: ViewInfo) -> MotionResult {
    let last = last_line(text);
    let bottom = (view.top + view.height.max(1) - 1).min(last);
    let line = match motion {
        Motion::ScreenTop => {
            let target = view.top + n - 1;
            if view.top > 0 {
                target.max(view.top + view.scrolloff)
            } else {
                target
            }
        }
        Motion::ScreenBottom => {
            let target = bottom.saturating_sub(n - 1).max(view.top);
            if bottom < last {
                target.min(bottom.saturating_sub(view.scrolloff))
            } else {
                target
            }
        }
        _ => view.top + (bottom - view.top) / 2,
    };
    goto_line(text, line.min(last) + 1)
}

/// `g_`: the last non-blank char of the line `n - 1` lines below.
pub fn last_non_blank(text: &Rope, pos: usize, n: usize) -> usize {
    let line = text
        .char_to_line(pos)
        .saturating_add(n - 1)
        .min(last_line(text));
    let start = text.line_to_char(line);
    let len = line_len_no_eol(text, line);
    let chars: Vec<char> = text.line(line).chars().take(len).collect();
    let last = chars
        .iter()
        .rposition(|&c| c != ' ' && c != '\t')
        .unwrap_or(0);
    start + last
}

/// `|`: column `n` (counted from 1) of the line, in chars.
pub fn column(text: &Rope, pos: usize, n: usize) -> usize {
    let line = text.char_to_line(pos);
    text.line_to_char(line) + (n - 1).min(line_len_no_eol(text, line))
}
