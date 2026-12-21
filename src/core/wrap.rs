//! Smart soft-wrap layout: split a buffer line into screen rows.
//!
//! One algorithm drives rendering (`ui::editor_view`), screen-line motions
//! (`core::motion::line`), scrolling (`editor::view`), and mouse hit-testing
//! (`app::mouse`), so cursor cells, highlights and movement never drift.
//!
//! Each `WrapRow` holds a contiguous char slice and logical display-column
//! slice of its buffer line, plus the prefix width (hanging indent and wrap
//! indicator) drawn before continuation text.

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

use super::grapheme::grapheme_width;
use super::position::line_len_no_eol;
use super::width::char_col_at_display;

/// Settings that control how one buffer line wraps into screen rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrapConfig {
    /// Width of the text body in screen cells.
    pub body_width: usize,
    /// Tab stop width in screen cells.
    pub tab_width: usize,
    /// Break at whitespace word boundaries when a break point fits on the row.
    pub linebreak: bool,
    /// Indent continuation rows to match the line's leading indentation.
    pub breakindent: bool,
    /// Display width of the continuation-row wrap indicator, in cells.
    pub indicator_width: usize,
}

/// One screen row of a wrapped buffer line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrapRow {
    /// Start char offset from the start of the buffer line (inclusive).
    pub char_start: usize,
    /// End char offset from the start of the buffer line (exclusive).
    pub char_end: usize,
    /// Logical display column of `char_start`.
    pub col_start: usize,
    /// Logical display column of `char_end`.
    pub col_end: usize,
    /// Blank hanging-indent cells before the wrap indicator (0 on row 0).
    pub indent_cols: usize,
    /// Cells reserved for the wrap indicator (0 on row 0 or when too narrow).
    pub indicator_cols: usize,
}

impl WrapRow {
    /// Total prefix width before content cells (`indent_cols + indicator_cols`).
    #[must_use]
    pub const fn prefix_cols(self) -> usize {
        self.indent_cols + self.indicator_cols
    }

    /// Logical display width of the line slice drawn on this row.
    #[must_use]
    pub const fn content_cols(self) -> usize {
        self.col_end - self.col_start
    }
}

/// One grapheme cluster on a line with its char and logical display spans.
#[derive(Debug, Clone, Copy)]
struct Item {
    char_start: usize,
    char_end: usize,
    col_start: usize,
    col_end: usize,
    is_space: bool,
}

/// Display width of a wrap indicator string, in screen cells.
#[must_use]
pub fn indicator_width(indicator: &str) -> usize {
    let mut col = 0;
    for g in indicator.graphemes(true) {
        col += grapheme_width(g, 1, col);
    }
    col
}

/// Split `line` of `text` into wrapped screen rows under `cfg`.
///
/// Always returns at least one row. Rows partition `0..line_len_no_eol` into
/// contiguous, non-overlapping char ranges.
#[must_use]
pub fn wrap_line(text: &Rope, line: usize, cfg: WrapConfig) -> Vec<WrapRow> {
    let body_w = cfg.body_width.max(1);
    let items = line_items(text, line, cfg.tab_width);
    if items.is_empty() {
        return vec![WrapRow {
            char_start: 0,
            char_end: 0,
            col_start: 0,
            col_end: 0,
            indent_cols: 0,
            indicator_cols: 0,
        }];
    }
    let (cont_indent, cont_ind) = continuation_prefix(&items, body_w, cfg);
    let mut rows = Vec::new();
    let mut i = 0;
    while i < items.len() {
        let first = rows.is_empty();
        let (indent_cols, indicator_cols) = if first {
            (0, 0)
        } else {
            (cont_indent, cont_ind)
        };
        let avail = body_w.saturating_sub(indent_cols + indicator_cols).max(1);
        let end = next_row_end(&items, i, avail, cfg.linebreak);
        rows.push(WrapRow {
            char_start: items[i].char_start,
            char_end: items[end - 1].char_end,
            col_start: items[i].col_start,
            col_end: items[end - 1].col_end,
            indent_cols,
            indicator_cols,
        });
        i = end;
    }
    rows
}

/// Find the row index and screen x offset (inside the text body) for a char
/// offset `char_col` on a wrapped line.
#[must_use]
pub fn cursor_in_rows(
    rows: &[WrapRow],
    char_col: usize,
    logical_col: usize,
    body_width: usize,
) -> (usize, usize) {
    let row_idx = row_index_for_char(rows, char_col);
    let row = rows[row_idx];
    let raw_x = row.prefix_cols() + logical_col.saturating_sub(row.col_start);
    let max_x = body_width.saturating_sub(1);
    (row_idx, raw_x.min(max_x))
}

/// Index of the `WrapRow` that owns `char_col` (or the last row at EOL).
#[must_use]
pub fn row_index_for_char(rows: &[WrapRow], char_col: usize) -> usize {
    rows.iter()
        .position(|r| char_col < r.char_end)
        .unwrap_or_else(|| rows.len().saturating_sub(1))
}

/// Map a body-relative screen column `screen_x` on `rows[row_idx]` to a char
/// offset on `line`.
///
/// Clicking or moving into the prefix area clamps to the first char of the row.
/// Past the end of a non-final row, this clamps to the last grapheme of that
/// row instead of jumping onto the next row.
#[must_use]
pub fn char_col_at_row_x(
    text: &Rope,
    line: usize,
    rows: &[WrapRow],
    row_idx: usize,
    screen_x: usize,
    tab_width: usize,
) -> usize {
    let row = rows[row_idx];
    if row.char_start == row.char_end {
        return row.char_start;
    }
    let offset = screen_x.saturating_sub(row.prefix_cols());
    let target = row.col_start.saturating_add(offset);
    let is_last = row_idx + 1 == rows.len();
    if target >= row.col_end {
        if is_last {
            return row.char_end;
        }
        let col = if row.col_end > row.col_start {
            char_col_at_display(text, line, row.col_end - 1, tab_width)
        } else {
            row.char_start
        };
        return col.clamp(row.char_start, row.char_end.saturating_sub(1));
    }
    let col = char_col_at_display(text, line, target, tab_width);
    col.clamp(row.char_start, row.char_end.saturating_sub(1))
}

/// Decompose `line` (without its trailing newline) into grapheme items.
fn line_items(text: &Rope, line: usize, tab_width: usize) -> Vec<Item> {
    let start = text.line_to_char(line);
    let len = line_len_no_eol(text, line);
    if len == 0 {
        return Vec::new();
    }
    let content = text.slice(start..start + len).to_string();
    let mut items = Vec::new();
    let mut char_idx = 0;
    let mut col = 0;
    for g in content.graphemes(true) {
        let char_len = g.chars().count();
        let w = grapheme_width(g, tab_width, col);
        let is_space = g.chars().all(char::is_whitespace);
        items.push(Item {
            char_start: char_idx,
            char_end: char_idx + char_len,
            col_start: col,
            col_end: col + w,
            is_space,
        });
        char_idx += char_len;
        col += w;
    }
    items
}

/// Compute `(indent_cols, indicator_cols)` for continuation rows.
///
/// Leaves at least `min_text` columns for text so continuation rows never
/// collapse on narrow windows or deeply indented lines.
fn continuation_prefix(items: &[Item], body_w: usize, cfg: WrapConfig) -> (usize, usize) {
    let min_text = 20.min(body_w.div_ceil(2)).max(2.min(body_w));
    let max_prefix = body_w.saturating_sub(min_text);
    let ind_w = if cfg.indicator_width <= max_prefix {
        cfg.indicator_width
    } else {
        0
    };
    let indent_w = if cfg.breakindent {
        leading_indent_cols(items).min(max_prefix.saturating_sub(ind_w))
    } else {
        0
    };
    (indent_w, ind_w)
}

/// Leading indentation of a line in display columns, or 0 for an all-blank line.
fn leading_indent_cols(items: &[Item]) -> usize {
    for item in items {
        if !item.is_space {
            return item.col_start;
        }
    }
    0
}

/// Return the exclusive item index ending the row that starts at `start`.
///
/// Guarantees `end > start` even when the first grapheme exceeds `avail`.
fn next_row_end(items: &[Item], start: usize, avail: usize, linebreak: bool) -> usize {
    let row_col_start = items[start].col_start;
    let mut i = start;
    let mut seen_non_space = false;
    let mut last_break: Option<usize> = None;

    while i < items.len() {
        let used = items[i].col_end - row_col_start;
        if used > avail && i > start {
            return last_break.unwrap_or(i);
        }
        if !items[i].is_space {
            seen_non_space = true;
        } else if linebreak && seen_non_space {
            last_break = Some(i + 1);
        }
        i += 1;
        if used > avail {
            return i;
        }
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn smart_cfg(body_width: usize) -> WrapConfig {
        WrapConfig {
            body_width,
            tab_width: 4,
            linebreak: true,
            breakindent: true,
            indicator_width: 2,
        }
    }

    fn row_texts(text: &Rope, line: usize, rows: &[WrapRow]) -> Vec<String> {
        let start = text.line_to_char(line);
        rows.iter()
            .map(|r| {
                text.slice(start + r.char_start..start + r.char_end)
                    .to_string()
            })
            .collect()
    }

    #[test]
    fn empty_line_produces_one_empty_row() {
        let text = Rope::from_str("\n");
        let rows = wrap_line(&text, 0, smart_cfg(20));
        assert_eq!(
            rows,
            vec![WrapRow {
                char_start: 0,
                char_end: 0,
                col_start: 0,
                col_end: 0,
                indent_cols: 0,
                indicator_cols: 0,
            }]
        );
    }

    #[test]
    fn wraps_at_word_boundaries_without_splitting_words() {
        let text = Rope::from_str("alpha beta gamma delta epsilon zeta eta theta\n");
        let rows = wrap_line(&text, 0, smart_cfg(20));
        assert_eq!(
            row_texts(&text, 0, &rows),
            vec!["alpha beta gamma ", "delta epsilon ", "zeta eta theta"]
        );
        assert_eq!(rows[0].prefix_cols(), 0);
        assert_eq!(rows[1].indent_cols, 0);
        assert_eq!(rows[1].indicator_cols, 2);
        assert_eq!(rows[2].indicator_cols, 2);
    }

    #[test]
    fn overlong_word_falls_back_to_column_split() {
        let text = Rope::from_str("abcdefghijklmnopqrstuvwx\n");
        let rows = wrap_line(&text, 0, smart_cfg(10));
        assert_eq!(
            row_texts(&text, 0, &rows),
            vec!["abcdefghij", "klmnopqr", "stuvwx"]
        );
        assert_eq!(rows[1].prefix_cols(), 2);
    }

    #[test]
    fn column_mode_splits_mid_word_when_linebreak_off() {
        let text = Rope::from_str("alpha beta gamma delta\n");
        let cfg = WrapConfig {
            body_width: 10,
            tab_width: 4,
            linebreak: false,
            breakindent: false,
            indicator_width: 0,
        };
        let rows = wrap_line(&text, 0, cfg);
        assert_eq!(
            row_texts(&text, 0, &rows),
            vec!["alpha beta", " gamma del", "ta"]
        );
    }

    #[test]
    fn hanging_indent_aligns_continuation_rows_and_avoids_blank_first_row() {
        let text = Rope::from_str("    let value = something_really_long_here;\n");
        let rows = wrap_line(&text, 0, smart_cfg(20));
        assert_eq!(
            row_texts(&text, 0, &rows),
            vec!["    let value = ", "something_real", "ly_long_here;"]
        );
        assert_eq!(rows[0].prefix_cols(), 0);
        assert_eq!(rows[1].indent_cols, 4);
        assert_eq!(rows[1].indicator_cols, 2);
        assert_eq!(rows[1].prefix_cols(), 6);
    }

    #[test]
    fn indented_overlong_first_word_does_not_leave_blank_row_zero() {
        let text = Rope::from_str("        superlongwordthatdoesnotfit\n");
        let rows = wrap_line(&text, 0, smart_cfg(20));
        assert_eq!(
            row_texts(&text, 0, &rows),
            vec!["        superlongwor", "dthatdoesn", "otfit"]
        );
        assert_eq!(rows[1].indent_cols, 8);
        assert_eq!(rows[1].indicator_cols, 2);
    }

    #[test]
    fn deep_indent_clamps_prefix_to_leave_text_room() {
        let text = Rope::from_str("                    alpha beta gamma\n");
        let rows = wrap_line(&text, 0, smart_cfg(20));
        assert!(rows.len() >= 2);
        // body_w = 20 -> min_text = 10, max_prefix = 10 -> indent 8 + indicator 2.
        assert_eq!(rows[1].indent_cols, 8);
        assert_eq!(rows[1].indicator_cols, 2);
        assert_eq!(rows[1].prefix_cols(), 10);
    }

    #[test]
    fn tabs_and_wide_chars_never_split_across_rows() {
        let text = Rope::from_str("\t日本語 alpha beta\n");
        let rows = wrap_line(&text, 0, smart_cfg(11));
        // '\t' = cols 0..4, '日' = 4..6, '本' = 6..8, '語' = 8..10, ' ' = 10..11.
        assert_eq!(rows[0].col_start, 0);
        assert_eq!(rows[0].col_end, 11);
        assert_eq!(row_texts(&text, 0, &rows)[0], "\t日本語 ");
        // Continuation row keeps tab indent (4) + indicator (2) -> clamped to max_prefix 5.
        // body_w=11 -> min_text=6, max_prefix=5 -> ind=2, indent=3.
        assert_eq!(rows[1].indent_cols, 3);
        assert_eq!(rows[1].indicator_cols, 2);
    }

    #[test]
    fn wide_char_at_exact_boundary_moves_to_next_row() {
        let text = Rope::from_str("123456789日a\n");
        let cfg = WrapConfig {
            body_width: 10,
            tab_width: 4,
            linebreak: false,
            breakindent: false,
            indicator_width: 0,
        };
        let rows = wrap_line(&text, 0, cfg);
        // 9 ASCII chars fill cols 0..9; '日' (width 2) would reach 11 > 10.
        assert_eq!(row_texts(&text, 0, &rows), vec!["123456789", "日a"]);
    }

    #[test]
    fn narrow_width_one_always_makes_progress() {
        let text = Rope::from_str("日a\n");
        let rows = wrap_line(&text, 0, smart_cfg(1));
        assert_eq!(row_texts(&text, 0, &rows), vec!["日", "a"]);
        assert_eq!(rows[1].prefix_cols(), 0);
    }

    #[test]
    fn cursor_and_hit_testing_round_trip_with_prefix() {
        let text = Rope::from_str("    alpha beta gamma delta\n");
        let rows = wrap_line(&text, 0, smart_cfg(20));
        // Row 0: "    alpha beta " (cols 0..15)
        // Row 1: "gamma delta" (cols 15..26, indent 4, ind 2 -> prefix 6)
        assert_eq!(
            row_texts(&text, 0, &rows),
            vec!["    alpha beta ", "gamma delta"]
        );
        // 'g' of gamma is char 15, logical col 15 -> row 1, screen x = 6.
        assert_eq!(cursor_in_rows(&rows, 15, 15, 20), (1, 6));
        // 'd' of delta is char 21, logical col 21 -> row 1, screen x = 12.
        assert_eq!(cursor_in_rows(&rows, 21, 21, 20), (1, 12));
        // Clicking in prefix of row 1 clamps to 'g' (char 15).
        assert_eq!(char_col_at_row_x(&text, 0, &rows, 1, 2, 4), 15);
        // Clicking at screen x = 12 on row 1 hits 'd' (char 21).
        assert_eq!(char_col_at_row_x(&text, 0, &rows, 1, 12, 4), 21);
        // Clicking past content on row 0 stays on row 0 (char 14, trailing space).
        assert_eq!(char_col_at_row_x(&text, 0, &rows, 0, 19, 4), 14);
    }

    #[test]
    fn indicator_width_counts_cells() {
        assert_eq!(indicator_width(""), 0);
        assert_eq!(indicator_width("↪"), 1);
        assert_eq!(indicator_width("↪ "), 2);
    }
}
