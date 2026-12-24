//! Display width: how many screen cells a char uses.
//!
//! A char index tells where a char is in the text. A display column tells
//! where it is on the screen. They are different when a line has:
//!
//! - a tab: it moves to the next tab stop (1 to `tab_width` cells);
//! - a wide char (CJK, most emoji): 2 cells;
//! - a control char: 2 cells, because vibi shows it as `^X`;
//! - a combining char: 0 cells (Phase 3 groups it with its base char).
//!
//! `j` and `k` keep a display column, not a char column. Then the cursor
//! stays in the same screen column across lines with tabs or wide chars.

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthChar;

use super::grapheme::grapheme_width;
use super::position::line_text;

/// The number of cells that `c` uses when it starts at display column
/// `at_col`. `at_col` matters only for a tab.
pub fn char_width(c: char, tab_width: usize, at_col: usize) -> usize {
    if c == '\t' {
        let tab_width = tab_width.max(1);
        return tab_width - at_col % tab_width;
    }
    if c.is_control() {
        return 2;
    }
    c.width().unwrap_or(0)
}

/// The display column where the char at `char_col` on `line` starts.
///
/// A `char_col` past the end of the line gives the column after the last
/// char.
pub fn display_col(text: &Rope, line: usize, char_col: usize, tab_width: usize) -> usize {
    let mut col = 0;
    let mut seen = 0;
    for g in line_text(text, line).graphemes(true) {
        if seen >= char_col {
            break;
        }
        col += grapheme_width(g, tab_width, col);
        seen += g.chars().count();
    }
    col
}

/// The char column of the grapheme that covers `display_col` on `line`.
///
/// If `display_col` is inside a wide grapheme or a tab, the result is the
/// start char of that grapheme. If it is past the end of the line, the
/// result is the line length.
pub fn char_col_at_display(text: &Rope, line: usize, target_col: usize, tab_width: usize) -> usize {
    chars_before_col(&line_text(text, line), 0, target_col, tab_width)
}

/// The number of chars in `s` before the grapheme that covers `target_col`,
/// if `s` starts at display column `start_col`. All of the chars if `s` ends
/// before `target_col`.
pub fn chars_before_col(s: &str, start_col: usize, target_col: usize, tab_width: usize) -> usize {
    let mut col = start_col;
    let mut chars = 0;
    for g in s.graphemes(true) {
        col += grapheme_width(g, tab_width, col);
        if col > target_col {
            break;
        }
        chars += g.chars().count();
    }
    chars
}

#[cfg(test)]
mod tests {
    use super::*;
    use ropey::Rope;

    #[test]
    fn tab_width_to_next_stop() {
        assert_eq!(char_width('\t', 4, 0), 4);
        assert_eq!(char_width('\t', 4, 1), 3);
        assert_eq!(char_width('\t', 4, 4), 4);
    }

    #[test]
    fn wide_chars_are_two() {
        assert_eq!(char_width('日', 4, 0), 2);
        assert_eq!(char_width('👍', 4, 0), 2);
        assert_eq!(char_width('a', 4, 0), 1);
    }

    #[test]
    fn control_chars_are_two() {
        assert_eq!(char_width('\x01', 4, 0), 2);
        assert_eq!(char_width('\x7f', 4, 0), 2);
    }

    #[test]
    fn display_col_with_tab_and_wide() {
        let text = Rope::from_str("\t日x\n");
        assert_eq!(display_col(&text, 0, 0, 4), 0);
        assert_eq!(display_col(&text, 0, 1, 4), 4);
        assert_eq!(display_col(&text, 0, 2, 4), 6);
        assert_eq!(display_col(&text, 0, 3, 4), 7);
    }

    #[test]
    fn char_col_at_display_inside_wide_char_rounds_down() {
        let text = Rope::from_str("日本x");
        assert_eq!(char_col_at_display(&text, 0, 0, 4), 0);
        assert_eq!(char_col_at_display(&text, 0, 1, 4), 0);
        assert_eq!(char_col_at_display(&text, 0, 2, 4), 1);
        assert_eq!(char_col_at_display(&text, 0, 4, 4), 2);
        assert_eq!(char_col_at_display(&text, 0, 99, 4), 3);
    }
}
