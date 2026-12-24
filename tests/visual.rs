//! Visual modes: v, V and <C-v>, and the operators on a selection.

use vibi::editor::mode::{Mode, VisualKind};
use vibi::testing::harness::Harness;

#[track_caller]
fn case(before: &str, keys: &str, after: &str) {
    let mut h = Harness::new(before);
    h.keys(keys);
    assert_eq!(h.markup(), after, "{keys:?} on {before:?}");
    assert_eq!(h.mode(), Mode::Normal, "{keys:?} must end in normal mode");
}

#[test]
fn v_motion_d() {
    case("|foo bar baz", "vwd", "|ar baz");
    case("foo |bar baz", "ved", "foo | baz");
    case("ab|cdef", "vllohd", "a|f");
}

#[test]
fn capital_v_linewise() {
    case("a\n|b\nc\nd", "Vjd", "a\n|d");
    case("a\n|b", "Vd", "|a");
    case("|a\nb\nc", "Vjy", "|a\nb\nc");
}

#[test]
fn ctrl_v_block_delete() {
    case("|abcd\nefgh\nijkl", "<C-v>jld", "|cd\ngh\nijkl");
    case("|abcd\nef\nijkl", "<C-v>jjlld", "|d\n\nl");
}

#[test]
fn ctrl_v_with_wide_chars() {
    case("|日本x\nabcd", "<C-v>jld", "|本x\ncd");
}

#[test]
fn modes_switch_and_exit() {
    let mut h = Harness::new("|abc");
    h.keys("v");
    assert_eq!(h.mode(), Mode::Visual(VisualKind::Char));
    assert!(h.screen().contains("VIS"));
    h.keys("V");
    assert_eq!(h.mode(), Mode::Visual(VisualKind::Line));
    assert!(h.screen().contains("V-L"));
    h.keys("<C-v>");
    assert!(h.screen().contains("V-B"));
    h.keys("<C-v>");
    assert_eq!(h.mode(), Mode::Normal);
    h.keys("v<Esc>");
    assert_eq!(h.mode(), Mode::Normal);
}

#[test]
fn gv_reselects() {
    case("|abc def", "vlygvd", "|c def");
}

#[test]
fn visual_change_and_replace() {
    case("|foo bar", "vecX<Esc>", "|X bar");
    case("|abc", "vlrx", "|xxc");
    case("|ab\ncd", "Vjrx", "|xx\nxx");
}

#[test]
fn visual_join_and_case() {
    case("|a\nb\nc", "VjjJ", "a b| c");
    case("|abc", "vlU", "|ABc");
    case("|ABC", "vlu", "|abC");
    case("|aBc", "v$~", "|AbC");
}

#[test]
fn visual_p_replaces_and_yanks_old() {
    let mut h = Harness::new("|foo bar");
    h.keys("yewvep");
    assert_eq!(h.text(), "foo foo");
    h.keys("0vep");
    assert_eq!(h.text(), "bar foo");
}

#[test]
fn block_insert_on_each_line() {
    case("|ab\ncd\nef", "<C-v>jjIX<Esc>", "|Xab\nXcd\nXef");
}

#[test]
fn block_change_on_each_line() {
    case(
        "a|bcd\nabcd\nabcd\n",
        "<C-v>jjcX<Esc>",
        "a|Xcd\naXcd\naXcd\n",
    );
    case("|abcd\nabcd\nabcd\n", "<C-v>jjlcX<Esc>", "|Xcd\nXcd\nXcd\n");
    case("abcd\nab|cd", "<C-v>khcXYZ<Esc>", "aXY|Zd\naXYZd");
    case("a|b\nabcd\nabc", "<C-v>jj$cX<Esc>", "a|X\naX\naX");
    case("ab|cd\na\nabcd", "<C-v>jjcX<Esc>", "ab|Xd\na\nabXd");
    case("|日本x\n日本x", "<C-v>jcé<Esc>", "|é本x\né本x");
    case("|e\u{301}bc\nabc", "l<C-v>jcX<Esc>", "e\u{301}|Xc\naXc");
}

#[test]
fn block_change_that_types_nothing() {
    case("|abcd\nabcd\nabcd", "<C-v>jjlc<Esc>", "|cd\ncd\ncd");
    case("a|bcd\nabcd\nabcd", "<C-v>jjlc<Esc>", "|ad\nad\nad");
    case("|ab\nab", "<C-v>jlc<Esc>", "|\n");
}

#[test]
fn block_change_is_one_undo_step() {
    let mut h = Harness::new("a|bcd\nabcd\n");
    h.keys("<C-v>jcXY<Esc>");
    assert_eq!(h.text(), "aXYcd\naXYcd\n");
    h.keys("u");
    assert_eq!(h.text(), "abcd\nabcd\n");
    h.keys("<C-r>");
    assert_eq!(h.text(), "aXYcd\naXYcd\n");
}

#[test]
fn block_append_on_ragged_lines() {
    case("|abc\nd\nefg", "<C-v>jjlAX<Esc>", "ab|Xc\ndX\nefXg");
}

#[test]
fn block_insert_is_one_undo() {
    let mut h = Harness::new("|ab\ncd");
    h.keys("<C-v>jIXY<Esc>u");
    assert_eq!(h.text(), "ab\ncd");
}

#[test]
fn visual_selection_screen() {
    let mut h = Harness::with_size("|abcd\nefgh\nijkl", 24, 6);
    h.keys("l<C-v>jl");
    h.assert_screen("p2_visual_block");
    let theme_bg = h.app.editor.config.theme.selection.bg;
    let cell = |x, y| h.app.backend().screen.get(x, y).and_then(|c| c.style.bg);
    assert_eq!(cell(5, 0), theme_bg);
    assert_eq!(cell(6, 1), theme_bg);
    assert_ne!(cell(4, 1), theme_bg);
}
