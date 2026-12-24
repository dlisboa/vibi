//! The line break at the end of a line in the visual modes. The cursor can
//! go one place past the last char, and an operator then takes the line
//! break. The expected results are those of Vim, except where a test says
//! otherwise.

use vibi::editor::mode::Mode;
use vibi::testing::harness::Harness;

const TWO: &str = "|ab\ncd\n";
const RAGGED: &str = "|abcd\nx\nefgh\n";
/// The second line is empty.
const GAP: &str = "|ab\n\ncd\n";

#[track_caller]
fn case(before: &str, keys: &str, after: &str) {
    let mut h = Harness::new(before);
    h.keys(keys);
    assert_eq!(h.markup(), after, "{keys:?} on {before:?}");
    assert_eq!(h.mode(), Mode::Normal, "{keys:?} must end in normal mode");
}

#[test]
fn l_goes_to_the_line_break() {
    case(TWO, "vlllld", "|cd\n");
    case(TWO, "v3ld", "|cd\n");
    case(TWO, "$vld", "a|cd\n");
    case(TWO, "v<Right><Right>d", "|cd\n");
    case(TWO, "vllllhd", "|\ncd\n");
    // A grapheme cluster is one step.
    case("|ae\u{301}\ncd\n", "vlld", "|cd\n");
}

#[test]
fn dollar_goes_to_the_line_break() {
    case(TWO, "v$d", "|cd\n");
    case(TWO, "v<End>d", "|cd\n");
    case(TWO, "v$hd", "|\ncd\n");
    case("|ab\ncd\nef\n", "v$jd", "|ef\n");
    case(RAGGED, "v2$d", "|efgh\n");
    case(RAGGED, "Gv$kd", "abcd\nx|fgh\n");
}

#[test]
fn dollar_after_an_operator_stops_before_the_line_break() {
    case(TWO, "d$", "|\ncd\n");
    case(TWO, "$x", "|a\ncd\n");
    case(TWO, "$ld0", "|b\ncd\n");
}

#[test]
fn j_and_k_go_to_the_line_break_of_a_shorter_line() {
    case(RAGGED, "llvjd", "ab|efgh\n");
    case(RAGGED, "Gllvkd", "abcd\nx|h\n");
    case(RAGGED, "vllllgjd", "|efgh\n");
    case(RAGGED, "v10|d", "|x\nefgh\n");
    // The column comes back on a longer line.
    case(RAGGED, "vlljjd", "|h\n");
}

#[test]
fn operators_take_the_line_break() {
    case(TWO, "v$cX<Esc>", "|Xcd\n");
    case(TWO, "yiwv$p", "a|bcd\n");
    case(TWO, "yyv$p", "\n|ab\ncd\n");
    case(TWO, "v$rx", "|xx\ncd\n");
    case(TWO, "v$~", "|AB\ncd\n");
    case(TWO, "v$J", "ab| cd\n");
    case(TWO, "v$>", "\t|ab\ncd\n");
    assert_eq!(Harness::new(TWO).keys("v$y$p").text(), "abab\n\ncd\n");
}

#[test]
fn surround_leaves_the_line_break_outside() {
    case(TWO, "v$S)", "|(ab)\ncd\n");
    case(TWO, "vlllS)", "|(ab)\ncd\n");
}

#[test]
fn the_last_line_break_of_the_text_stays() {
    case(TWO, "jv$d", "ab\n|\n");
    case(TWO, "jvlllld", "ab\n|\n");
    case(TWO, "jv$cX<Esc>", "ab\n|X\n");
    case(TWO, "v$jd", "|\n");
    // No line break at the end of the text: see `docs/known-issues.md`.
    case("|ab\ncd", "jv$d", "a|b\n");
    case("|ab\ncd", "v$d", "|cd");
}

#[test]
fn an_empty_line_is_only_its_line_break() {
    case(GAP, "jvd", "ab\n|cd\n");
    case(GAP, "jvld", "ab\n|cd\n");
    case(GAP, "jvhd", "ab\n|cd\n");
    case(GAP, "jvjd", "ab\n|d\n");
    case(GAP, "jvkd", "|cd\n");
}

#[test]
fn a_block_can_be_one_column_wider_than_the_line() {
    case("|ab\nabcd\n", "<C-v>lljd", "|\nd\n");
    case(RAGGED, "Gll<C-v>kd", "abcd\n|x\neh\n");
    // `$` counts from the column of the shorter line, as in Vim.
    case(RAGGED, "Gll<C-v>$kd", "abcd\n|x\ne\n");
}

#[test]
fn the_cursor_is_on_a_char_after_visual_mode() {
    case(TWO, "v$<Esc>", "a|b\ncd\n");
    case(TWO, "vlll<Esc>", "a|b\ncd\n");
    case(TWO, "v$<Esc>`>x", "|a\ncd\n");
}

#[test]
fn gv_selects_the_line_break_again() {
    case(TWO, "vlll<Esc>jgvd", "|cd\n");
    case(TWO, "v$<Esc>jgvd", "|cd\n");
}

/// The search of `<C-n>` cannot find a line break, so the selection leaves
/// it out.
#[test]
fn ctrl_n_selects_the_text_without_the_line_break() {
    case("|foo\nfoo\n", "v$<C-n>cX<Esc>", "|X\n|X\n");
}

#[test]
fn a_selected_line_break_has_one_cell() {
    let mut h = Harness::with_size("|ab\ncd\n", 24, 6);
    h.keys("v$");
    let selected = h.app.editor.config.theme.selection.bg;
    let row = |h: &Harness| -> Vec<bool> {
        let screen = &h.app.backend().screen;
        let bg = |x| screen.get(x, 0).and_then(|cell| cell.style.bg);
        (4..8).map(|x| bg(x) == selected).collect()
    };
    assert_eq!(
        row(&h),
        [true, true, true, false],
        "a, b and the line break"
    );
    h.keys("o");
    assert_eq!(row(&h), [true, true, true, false], "the cursor is on `a`");
    h.keys("oh");
    assert_eq!(row(&h), [true, true, false, false]);
}
