//! Line motions: `h l j k 0 ^ $ G gg`.

use ropey::Rope;

use super::{Motion, MotionCtx, MotionKind, MotionResult, ViewInfo, repeat};
use crate::core::chars::is_blank;
use crate::core::cursor::Cursor;
use crate::core::grapheme::{next_grapheme, prev_grapheme};
use crate::core::position::{
    first_non_blank, last_line, line_bounds, line_end_char, line_len_no_eol, visible_line,
};
use crate::core::width::{char_col_at_display, display_col};

/// `h`: one grapheme cluster to the left. Never leave the line.
pub fn left(text: &Rope, pos: usize) -> Option<usize> {
    let prev = prev_grapheme(text, pos);
    (prev < pos).then_some(prev)
}

/// `l`: one grapheme cluster to the right. The result can be the position of
/// the line ending, so that `dl`/`x` at the last grapheme works.
pub fn right(text: &Rope, pos: usize) -> Option<usize> {
    let next = next_grapheme(text, pos);
    (next > pos).then_some(next)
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
    ctx: &MotionCtx<'_>,
) -> Option<MotionResult> {
    let tab = ctx.tab_width;
    let pos = cursor.pos.min(text.len_chars());
    let line = visible_line(text, pos);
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
        pos: ctx.clamp(text, text.line_to_char(target) + col),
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
    ctx: &MotionCtx<'_>,
) -> Option<MotionResult> {
    let tab = ctx.tab_width;
    let view = ctx.view.unwrap_or_default();
    if !view.soft_wrap || view.body_width == 0 {
        return vertical(text, cursor, n, down, ctx);
    }
    let w = view.body_width;
    let pos = cursor.pos.min(text.len_chars());
    let line = visible_line(text, pos);
    let col = display_col(text, line, pos - text.line_to_char(line), tab);
    let x = cursor.want_col.unwrap_or(col) % w;
    let start = (line, col / w);
    let (line, sub) = if down {
        repeat(n, start, |row| row_below(text, row, tab, w))?
    } else {
        repeat(n, start, |row| row_above(text, row, tab, w))?
    };
    let target_col = char_col_at_display(text, line, sub * w + x, tab);
    Some(MotionResult {
        pos: ctx.clamp(text, text.line_to_char(line) + target_col),
        kind: MotionKind::Exclusive,
        want_col: Some(x),
    })
}

/// The screen row below `row`. A row is a line, and a row inside that line.
fn row_below(text: &Rope, row: (usize, usize), tab: usize, w: usize) -> Option<(usize, usize)> {
    let (line, sub) = row;
    if sub + 1 < line_screen_rows(text, line, tab, w) {
        Some((line, sub + 1))
    } else {
        (line < last_line(text)).then_some((line + 1, 0))
    }
}

/// The screen row above `row`.
fn row_above(text: &Rope, row: (usize, usize), tab: usize, w: usize) -> Option<(usize, usize)> {
    let (line, sub) = row;
    if sub > 0 {
        return Some((line, sub - 1));
    }
    let above = line.checked_sub(1)?;
    Some((above, line_screen_rows(text, above, tab, w) - 1))
}

/// Number of visual rows a buffer line uses at wrap width `w`.
fn line_screen_rows(text: &Rope, line: usize, tab: usize, w: usize) -> usize {
    let width = display_col(text, line, line_len_no_eol(text, line), tab);
    width.max(1).div_ceil(w)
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

/// `$`: the last char of the line `n - 1` lines below, or its line ending in
/// a visual mode. Sets `want_col` to `usize::MAX`, so that `j` and `k` then
/// go to the end of each line.
pub fn line_end(text: &Rope, pos: usize, n: usize, ctx: &MotionCtx<'_>) -> MotionResult {
    let line = line_below(text, pos, n - 1);
    MotionResult {
        pos: ctx.clamp(text, line_end_char(text, line)),
        kind: MotionKind::Inclusive,
        want_col: Some(usize::MAX),
    }
}

/// The line `n` lines below `pos`, or the last line.
fn line_below(text: &Rope, pos: usize, n: usize) -> usize {
    text.char_to_line(pos)
        .saturating_add(n)
        .min(last_line(text))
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
    let line = line_bounds(text, line_below(text, pos, n - 1));
    line.clone()
        .rfind(|&i| !is_blank(text.char(i)))
        .unwrap_or(line.start)
}

/// `|`: column `n` (counted from 1) of the line, in chars.
pub fn column(text: &Rope, pos: usize, n: usize) -> usize {
    let line = text.char_to_line(pos);
    text.line_to_char(line) + (n - 1).min(line_len_no_eol(text, line))
}
