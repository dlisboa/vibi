//! Insert mode: entering, typing, special keys, counts and undo.

use vibi::editor::mode::Mode;
use vibi::event::Event;
use vibi::testing::harness::Harness;

#[track_caller]
fn case(before: &str, keys: &str, after: &str) {
    let mut h = Harness::new(before);
    h.keys(keys);
    assert_eq!(h.markup(), after, "{keys:?} on {before:?}");
    assert_eq!(h.mode(), Mode::Normal, "{keys:?} must end in normal mode");
}

#[test]
fn i_types_and_esc_moves_left() {
    case("ab|c", "ixy<Esc>", "abx|yc");
    let mut h = Harness::new("|a");
    h.keys("i");
    assert_eq!(h.mode(), Mode::Insert);
    h.keys("Z");
    assert_eq!(h.markup(), "Z|a");
}

#[test]
fn a_and_capital_a() {
    case("a|bc", "aX<Esc>", "ab|Xc");
    case("ab|c", "aX<Esc>", "abc|X");
    case("a|bc\nd", "AX<Esc>", "abc|X\nd");
    case("|\nd", "aX<Esc>", "|X\nd");
}

#[test]
fn capital_i_goes_to_first_non_blank() {
    case("  ab|c", "IX<Esc>", "  |Xabc");
}

#[test]
fn o_copies_indent() {
    case("  a|b\nc", "ox<Esc>", "  ab\n  |x\nc");
    case("a|b", "ox<Esc>", "ab\n|x\n");
    case("a|b\n", "ox<Esc>", "ab\n|x\n");
}

#[test]
fn capital_o_on_first_line() {
    case("  a|b", "Ox<Esc>", "  |x\n  ab");
}

#[test]
fn enter_splits_and_indents() {
    case("    ab|cd", "i<CR><Esc>", "    ab\n   | cd");
    case("ab|cd", "i<CR>x<Esc>", "ab\n|xcd");
}

#[test]
fn backspace_and_delete() {
    case("ab|c", "i<BS><Esc>", "|ac");
    case("ab\n|cd", "i<BS><Esc>", "a|bcd");
    case("|abc", "i<BS><Esc>", "|abc");
    case("a|bc", "i<Del><Esc>", "|ac");
}

#[test]
fn ctrl_w_and_ctrl_u() {
    case("foo bar|", "a<C-w><Esc>", "foo| ");
    case("foo bar  |x", "i<C-w><Esc>", "foo| x");
    case("  foo bar|", "a<C-u><Esc>", "|");
    case("a\n|b", "i<C-w><Esc>", "|ab");
}

#[test]
fn tab_inserts_tab_by_default_and_expands_with_expandtab() {
    case("a|b", "i<Tab><Esc>", "a|\tb");
    case("|", "i<Tab>x<Esc>", "\t|x");
    case("a|b", ":set et<CR>i<Tab><Esc>", "a  | b");
    case("|", ":set et<CR>i<Tab>x<Esc>", "    |x");
}

#[test]
fn arrows_move_in_insert_mode() {
    case("a|bc", "i<Right><Right>X<Esc>", "abc|X");
    case("ab|c", "i<Left>X<Esc>", "a|Xbc");
}

#[test]
fn count_insert_repeats() {
    case("|", "3ihi<Esc>", "hihih|i");
    case("|a", "2ox<Esc>", "a\nx\n|x\n");
}

#[test]
fn insert_session_is_one_undo() {
    let mut h = Harness::new("a|b");
    h.keys("ixyz<CR>w<Esc>");
    assert_eq!(h.text(), "axyz\nwb");
    h.keys("u");
    assert_eq!(h.markup(), "a|b");
}

#[test]
fn paste_event_is_one_change() {
    let mut h = Harness::new("a|b");
    h.keys("i");
    h.app.handle_event(Event::Paste("one\ntwo".into()));
    h.keys("<Esc>");
    assert_eq!(h.text(), "aone\ntwob");
    h.keys("u");
    assert_eq!(h.text(), "ab");
}

#[test]
fn paste_in_normal_mode_inserts_before_cursor() {
    let mut h = Harness::new("a|b");
    h.app.handle_event(Event::Paste("XY".into()));
    h.keys("");
    assert_eq!(h.markup(), "aX|Yb");
    assert_eq!(h.mode(), Mode::Normal);
}

#[test]
fn status_shows_insert_mode() {
    let mut h = Harness::new("|a");
    h.keys("i");
    assert!(h.screen().contains("INS"));
}
