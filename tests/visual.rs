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
fn the_end_of_visual_mode_puts_the_cursor_on_a_char() {
    // `vi{` selects whole lines, so its head is on a line break.
    case("f {\n  |ab\n}\n", "vi{<Esc>", "f {\n  a|b\n}\n");
    case("f {\n  |ab\n}\n", "vi{<Esc>x", "f {\n  |a\n}\n");
    case("f {\n  |ab\n}\n", "vi{vx", "f {\n  |a\n}\n");
    case("f {\n  |ab\n}\n", "vi{V<Esc>x", "f {\n  |a\n}\n");
    case("f {\n  |ab\n}\n", "vi{:<Esc>x", "f {\n  |a\n}\n");
    // An empty line has no char: the cursor is on its line break.
    case("f {\n|\n}\n", "vi{<Esc>", "f {\n|\n}\n");
    // `gv` and the marks still have the full selection.
    case("f {\n  |ab\n}\n", "vi{<Esc>gvd", "f {\n|}\n");
    case("f {\n  |ab\n}\n", "vi{<Esc>:'<lt>,'>d<CR>", "f {\n|}\n");
}

#[test]
fn gv_reselects() {
    case("|abc def", "vlygvd", "|c def");
}

#[test]
fn gv_after_the_selected_line_becomes_shorter() {
    let text = "foo\n|xxxxxxbar\n";
    case(text, "$V<Esc>:%s/x//g<CR>gvS)", "foo\n|(bar)\n");
    let text = "foo\n|xxxxxxbar\nbaz\nqux\n";
    case(text, "$V<Esc>:s/x//g<CR>gvd", "foo\n|baz\nqux\n");
    case("|foo bar\nxx\n", "wve<Esc>0xgvd", "oo b|xx\n");
}

#[test]
fn gv_follows_its_lines() {
    let text = "foo\n|bar\nbaz\nqux\n";
    case(text, "V<Esc>ggddgvd", "|baz\nqux\n");
    case(text, "V<Esc>ggOnew<Esc>gvd", "new\nfoo\n|baz\nqux\n");
    case(text, "V<Esc>Onew<Esc>gvd", "foo\nnew\n|baz\nqux\n");
    case(text, "V<Esc>kyypgvd", "foo\nfoo\n|baz\nqux\n");
    case(text, "V<Esc>kJgvd", "|baz\nqux\n");
    case(text, "V<Esc>ddgvd", "foo\n|qux\n");
    case(text, "V<Esc>I  <Esc>gvd", "foo\n|baz\nqux\n");
    case(text, "lvj<Esc>ggOab<CR>c<Esc>gvd", "ab\nc\nfoo\nb|z\nqux\n");
    case(text, "<C-v>jl<Esc>ggOnew<Esc>gvd", "new\nfoo\n|r\nz\nqux\n");
}

#[test]
fn gv_keeps_its_columns() {
    let text = "foo\n|bar\nbaz\nqux\n";
    case(text, "lv<Esc>Iab<Esc>gvd", "foo\na|bar\nbaz\nqux\n");
    case(text, "lv<Esc>>>gvd", "foo\n\t|ar\nbaz\nqux\n");
    case(text, "lvj<Esc>kJgvd", "foo\nb|z\nqux\n");
}

#[test]
fn gv_keeps_the_column_that_j_aims_for() {
    // After `$`, a block goes to the end of each line, also after a motion.
    let text = "|ab\nabcd\nabcdef\n";
    case(text, "<C-v>j$<Esc>gvjd", "|\n\n\n");
    case(text, "<C-v>j$dugvjd", "|\n\n\n");
    case(text, "<C-v>j$<Esc>ggOx<Esc>gvjd", "x\n|\n\n\n");
    case(text, "<C-v>j$<Esc>GAxyz<Esc>gvjd", "|\n\n\n");
    case(text, "<C-v>j$<Esc>gvAX<Esc>", "ab|X\nabcdX\nabcdef\n");
    // The block goes to the new end of a line that became longer.
    case(text, "<C-v>j$<Esc>Axyz<Esc>gvd", "|\n\nabcdef\n");
    // A second `<Esc>` stores it again.
    case(text, "<C-v>$<Esc>gv<Esc>gvjjd", "|\n\n\n");
    // Other columns are kept too: `j` goes back to column 4.
    case(
        "abcd|ef\nab\nabcdef\n",
        "<C-v>j<Esc>gvjd",
        "abcd|f\nab\nabcdf\n",
    );
}

#[test]
fn gv_of_deleted_lines_at_the_end() {
    case("a\nbcd\n|xyz\n", "V<Esc>ddgv", "a\n|bcd\n");
    case("a\nbcd\n|xyz", "V<Esc>ddgv", "a\n|bcd");
    case("a\n|bcd\nxyz\n", "Vj<Esc>jddgvd", "|a\n");
    case("|ab\n", "V<Esc>ddgv<Esc>", "|");
}

#[test]
fn gv_after_an_operator_on_the_selection() {
    let text = "foo\n|bar\nbaz\nqux\n";
    case(text, "VjUgvd", "foo\n|qux\n");
    case(text, "Vj>gvd", "foo\n|qux\n");
    case(text, "Vdgvd", "foo\n|qux\n");
    case("|foo bar", "viwUgvd", "| bar");
    case("{\n|ab\n}\n", "vi{<Esc>gvd", "{\n|}\n");
}

#[test]
fn gv_after_undo_and_redo() {
    let text = "foo\n|bar\nbaz\nqux\n";
    case(text, "Vjdugvd", "foo\n|qux\n");
    case(text, "VjduggOnew<Esc>gvd", "new\nfoo\n|qux\n");
    case(text, "VjdggOnew<Esc>uugvd", "foo\n|qux\n");
    case(text, "V<Esc>ggddu<C-r>gvd", "|baz\nqux\n");
    case(text, "ggddV<Esc>ugvd", "foo\n|baz\nqux\n");
    case(text, "Vj<Esc>ggxjdduggxgvd", "o\n|qux\n");
}

#[test]
fn gv_of_a_selection_in_an_open_undo_step() {
    let text = "|foo\nbar\nbaz\nqux\nend\n";
    case(text, ":g/a/normal Vd<CR>gvd", "foo\n|end\n");
    case(
        text,
        "Onew<CR><C-o>V<Esc><Esc>gvd",
        "new\n|foo\nbar\nbaz\nqux\nend\n",
    );
}

#[test]
fn gv_belongs_to_its_buffer() {
    let mut h = Harness::new("|foo\nbar\n");
    h.keys("Vj<Esc>:enew<CR>ione<CR>two<Esc>gvx");
    assert_eq!(h.text(), "one\ntw\n");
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
fn block_insert_and_change_on_a_line_that_ends_at_the_block() {
    case("|a\n\nb\n", "j<C-v>cdd<Esc>", "a\nd|d\nb\n");
    case("|a\n\n\nb\n", "j<C-v>jcxdd<Esc>", "a\nxd|d\nxdd\nb\n");
    case("a|bc\na\nabc\n", "<C-v>jjcX<Esc>", "a|Xc\naX\naXc\n");
    case("a|bc\na\nabc\n", "<C-v>jjIX<Esc>", "a|Xbc\naX\naXbc\n");
    case("a|bc\na\nabc\n", "<C-v>jj$cX<Esc>", "a|X\naX\naX\n");
    case("|abc\n\nabc\n", "<C-v>jjcX<Esc>", "|Xbc\nX\nXbc\n");
    case("|", "<C-v>cX<Esc>", "|X");
}

#[test]
fn block_insert_and_change_skip_a_line_that_ends_before_the_block() {
    case("a|bc\n\nabc\n", "<C-v>jjcX<Esc>", "a|Xc\n\naXc\n");
    case("ab|cd\na\nabcd\n", "<C-v>jjIX<Esc>", "ab|Xcd\na\nabXcd\n");
    // The left edge is in the second cell of the wide char.
    case("日|x\na\n日x\n", "<C-v>jjcX<Esc>", "日|X\na\n日X\n");
}

#[test]
fn block_change_without_text_keeps_the_register() {
    let mut h = Harness::new("|a\n\nb\n");
    h.keys("yiwj<C-v>cd<Esc>p");
    assert_eq!(h.text(), "a\nda\nb\n");
    h.keys("uu");
    assert_eq!(h.text(), "a\n\nb\n");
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

#[test]
fn a_selection_takes_the_whole_grapheme_cluster() {
    for (keys, after) in [
        ("vd", "xy"),
        ("<C-v>d", "xy"),
        ("vrz", "zxy"),
        ("vyP", "e\u{301}e\u{301}xy"),
    ] {
        let mut h = Harness::new("|e\u{301}xy");
        h.keys(keys);
        assert_eq!(h.text(), after, "{keys}");
    }
}

#[test]
fn a_block_yank_keeps_the_lines_with_no_text_in_the_block() {
    let mut h = Harness::new("|abc\n\nabc\n");
    h.keys("<C-v>jjy");
    let yank = h.app.editor.registers.get(None).expect("a yank");
    assert_eq!(yank.text, "a\n\na");
}
