//! Operators and simple edits, as table tests through the harness:
//! text with a `|` cursor, keys, and the expected text and cursor.

use vibi::editor::mode::Mode;
use vibi::testing::harness::Harness;

#[track_caller]
fn case(before: &str, keys: &str, after: &str) {
    let mut h = Harness::new(before);
    h.keys(keys);
    assert_eq!(h.markup(), after, "{keys:?} on {before:?}");
}

#[test]
fn delete_words() {
    case("foo |bar baz", "dw", "foo |baz");
    case("|foo bar baz", "d2w", "|baz");
    case("|foo bar baz", "2dw", "|baz");
    case("|foo bar", "de", "| bar");
    case("foo b|ar", "dw", "foo |b");
    case("foo ba|r", "dw", "foo b|a");
}

#[test]
fn dw_at_line_end_does_not_join() {
    case("foo |bar\nbaz", "dw", "foo| \nbaz");
    case("foo |bar\n  baz", "dw", "foo| \n  baz");
    case("foo b|ar\nbaz", "dw", "foo |b\nbaz");
    case("|foo\nbar", "dw", "|\nbar");
}

#[test]
fn delete_to_line_end_and_start() {
    case("ab|cd\nx", "d$", "a|b\nx");
    case("ab|cd\nx", "D", "a|b\nx");
    case("ab|cd", "d0", "|cd");
}

#[test]
fn delete_lines() {
    case("a\n|b\nc\n", "dd", "a\n|c\n");
    case("a\n|b\nc\n", "2dd", "|a\n");
    case("|a\nb\nc\n", "3dd", "|");
    case("a\nb\n|c\nd\n", "9dd", "a\n|b\n");
    case("  a\n|b\n  c\n", "dd", "  a\n  |c\n");
}

#[test]
fn dd_last_line_takes_previous_newline() {
    case("a\n|b", "dd", "|a");
    case("a\n|b\n", "dd", "|a\n");
}

#[test]
fn linewise_motions() {
    case("a\n|b\nc\nd", "dj", "a\n|d");
    case("a\nb\n|c\nd", "dk", "a\n|d");
    case("a\n|b\nc", "dG", "|a");
    case("a\n|b\nc", "dgg", "|c");
}

#[test]
fn find_motions_with_operators() {
    case("|a,b,c", "dfb", "|,c");
    case("|a,b,c", "dtb", "|b,c");
    case("a,b,|c", "dFa", "|c");
    case("|f(a(b)c)x", "d%", "|x");
    case("f|(a(b)c)x", "d%", "f|x");
}

#[test]
fn failed_motion_cancels_operator() {
    case("|abc", "dfz", "|abc");
    case("|abc", "dh", "|abc");
}

#[test]
fn change_enters_insert_mode() {
    let mut h = Harness::new("foo |bar baz");
    h.keys("cw");
    assert_eq!(h.markup(), "foo | baz", "cw acts like ce");
    assert_eq!(h.mode(), Mode::Insert);
    h.keys("<Esc>");
    assert_eq!(h.mode(), Mode::Normal);
    assert_eq!(h.markup(), "foo|  baz", "Esc moves the cursor left");
}

#[test]
fn cw_on_last_char_of_word_changes_only_that_char() {
    case("fo|o bar", "cw<Esc>", "f|o bar");
    case("a |b c", "cw<Esc>", "a|  c");
}

#[test]
fn cw_on_blank_acts_like_dw() {
    case("foo|  bar", "cw<Esc>", "fo|obar");
}

#[test]
fn cc_keeps_indent() {
    let mut h = Harness::new("a\n  |bcd\ne");
    h.keys("cc");
    assert_eq!(h.markup(), "a\n  |\ne");
    assert_eq!(h.mode(), Mode::Insert);
}

#[test]
fn change_to_eol_and_cl() {
    case("ab|cd", "C<Esc>", "a|b");
    case("ab|cd", "cl<Esc>", "a|bd");
    case("ab|cd", "c2l<Esc>", "a|b");
}

#[test]
fn x_and_capital_x() {
    case("a|bcd", "x", "a|cd");
    case("a|bcd", "2x", "a|d");
    case("ab|c", "x", "a|b");
    case("a|bcd", "9x", "|a");
    case("ab|c", "X", "a|c");
    case("ab|c", "5X", "|c");
    case("|abc", "X", "|abc");
}

#[test]
fn x_on_empty_line_does_nothing() {
    case("a\n|\nb", "x", "a\n|\nb");
}

#[test]
fn yank_and_paste_lines() {
    case("|a\nb\n", "yyp", "a\n|a\nb\n");
    case("a\n|b\n", "yyP", "a\n|b\nb\n");
    case("|a\nb", "yyjp", "a\nb\n|a");
    case("|a\nb\n", "yj2P", "|a\nb\na\nb\na\nb\n");
    case("  |x\n", "yyp", "  x\n  |x\n");
}

#[test]
fn yank_and_paste_chars() {
    case("|foo bar", "ywP", "foo| foo bar");
    case("|foo bar", "yep", "ffo|ooo bar");
    case("|ab", "yl3p", "aaa|ab");
    case("|ab\n\ncd", "yljp", "ab\n|a\ncd");
}

#[test]
fn delete_then_paste_moves_text() {
    case("|ab cd", "dw$p", "cdab| ");
    case("|a\nb\n", "ddp", "b\n|a\n");
}

#[test]
fn yank_moves_cursor_to_start() {
    case("foo b|ar", "yb", "foo |bar");
    case("foo b|ar", "y$", "foo b|ar");
}

#[test]
fn replace_char() {
    case("|abc", "rx", "|xbc");
    case("|abc", "3rx", "xx|x");
    case("|abc", "4rx", "|abc");
    case("a\n|\nb", "rx", "a\n|\nb");
}

#[test]
fn join_lines() {
    case("|a\n  b\nc", "J", "a| b\nc");
    case("|a\nb\nc", "3J", "a b| c");
    case("|f(\n)", "J", "f(|)");
    case("|a \nb", "J", "a |b");
    case("|a\n\nb", "J", "|a\nb");
    case("a\n|b", "J", "a\n|b");
}

#[test]
fn undo_and_redo() {
    let mut h = Harness::new("foo |bar baz");
    h.keys("dw");
    assert_eq!(h.markup(), "foo |baz");
    h.keys("u");
    assert_eq!(h.markup(), "foo |bar baz");
    h.keys("<C-r>");
    assert_eq!(h.markup(), "foo |baz");
}

#[test]
fn undo_with_nothing_to_undo_shows_message() {
    let mut h = Harness::new("|abc");
    h.keys("u");
    assert_eq!(h.message().as_deref(), Some("Already at oldest change"));
    h.keys("<C-r>");
    assert_eq!(h.message().as_deref(), Some("Already at newest change"));
}

#[test]
fn change_and_undo_is_one_step() {
    let mut h = Harness::new("foo |bar baz");
    h.keys("cw<Esc>u");
    assert_eq!(h.markup(), "foo |bar baz");
}

#[test]
fn count_undo() {
    let mut h = Harness::new("|abcd");
    h.keys("xxx2u");
    assert_eq!(h.markup(), "|bcd");
}

#[test]
fn empty_buffer_ops() {
    for keys in [
        "x", "dd", "p", "P", "J", "u", "D", "X", "dw", "cc<Esc>", "rx", "yyp", "<C-r>",
    ] {
        let mut h = Harness::new("|");
        h.keys(keys);
        assert!(h.text().len() <= 1, "{keys}: {:?}", h.text());
    }
}

#[test]
fn e_on_the_last_char_takes_that_char() {
    case("ab|c", "de", "a|b");
    case("ab|c\n", "dE", "a|b\n");
    case("ab|c", "3de", "a|b");
    case("ab|c", "yeP", "ab|cc");
    case("ab|c", "ceZ<Esc>", "ab|Z");
    case("x\n|y\n", "de", "x\n|\n");
    case("abc\n|", "de", "abc\n|");
}

#[test]
fn a_count_of_lines_does_nothing_on_the_last_line() {
    for keys in ["2dd", "2yy", "2>>", "2guu", "2ccZ<Esc>", "2SZ<Esc>", "2Y"] {
        case("a\n|B\n", keys, "a\n|B\n");
    }
    case("|a", "2dd", "|a");
    case("a\n|b\nc\n", "3dd", "|a\n");
}

#[test]
fn j_on_an_empty_line_adds_no_space() {
    case("|\nfoo", "J", "|foo");
    case("|\n  foo", "J", "|foo");
    case("a\n|\nfoo", "J", "a\n|foo");
}

#[test]
fn a_paste_of_chars_on_several_lines_puts_the_cursor_on_the_first() {
    case("|ab\ncd\nef\n", "vjyGp", "ab\ncd\ne|ab\ncf\n");
    case("|ab\ncd\nef\n", "vjyGP", "ab\ncd\n|ab\ncef\n");
    case("|ab\ncd\nef\n", "vjyG2p", "ab\ncd\ne|ab\ncab\ncf\n");
    case("|abc\n", "vly$p", "abca|b\n");
}

#[test]
fn a_visual_paste_of_chars_on_several_lines_puts_the_cursor_on_the_first() {
    case("|ab\ncd\nef\n", "vjyGvp", "ab\ncd\n|ab\ncf\n");
}
