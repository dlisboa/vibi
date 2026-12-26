//! Native multiple cursors.

use vibi::editor::mode::Mode;
use vibi::testing::harness::Harness;

#[track_caller]
fn text_after(before: &str, keys: &str) -> String {
    let mut h = Harness::new(before);
    h.keys(keys);
    h.text()
}

#[track_caller]
fn markup_after(before: &str, keys: &str) -> String {
    let mut h = Harness::new(before);
    h.keys(keys);
    h.markup()
}

fn cursor_count(h: &Harness) -> usize {
    h.app.editor.current().0.cursors.len()
}

#[test]
fn ctrl_n_then_c_changes_all() {
    assert_eq!(
        text_after("|foo bar foo", "<C-n><C-n>cbaz<Esc>"),
        "baz bar baz"
    );
}

#[test]
fn ctrl_x_skips_and_ctrl_p_removes() {
    assert_eq!(
        text_after("|foo foo foo", "<C-n><C-n><C-x>cX<Esc>"),
        "X foo X"
    );
    assert_eq!(
        text_after("|foo foo foo", "<C-n><C-n><C-n><C-p>cX<Esc>"),
        "X X foo"
    );
}

#[test]
fn alt_n_selects_all_matches() {
    let mut h = Harness::new("|foo x foo x foo");
    h.keys("<A-n>");
    assert_eq!(cursor_count(&h), 3);
    h.keys("cY<Esc>");
    assert_eq!(h.text(), "Y x Y x Y");
}

#[test]
fn alt_j_insert_columns() {
    assert_eq!(
        text_after("|ab\ncd\nef", "<A-j><A-j>iX<Esc>"),
        "Xab\nXcd\nXef"
    );
    assert_eq!(text_after("ab\ncd\n|ef", "<A-k>AY<Esc>"), "ab\ncdY\nefY");
}

#[test]
fn multi_dw_and_x() {
    assert_eq!(text_after("|a b\n|c d", "dw"), "b\nd");
    assert_eq!(text_after("|ab\n|cd", "x"), "b\nd");
    assert_eq!(text_after("|ab cd\n|ef gh", "D"), "\n");
}

#[test]
fn multi_dd_adjacent_lines() {
    assert_eq!(text_after("|a\n|b\nc", "dd"), "c");
}

#[test]
fn multi_dd_of_the_last_lines_without_a_final_line_break() {
    assert_eq!(markup_after("a\n|b\n|c", "dd"), "|a");
    assert_eq!(markup_after("a\n|b\n|c", "Vd"), "|a");
    assert_eq!(markup_after("|a\n|b\n|c", "dd"), "|");
    assert_eq!(markup_after("|a\nb\n|c\n|d", "dd"), "|b");
    assert_eq!(markup_after("a\n|b\nc\n|d", "dd"), "a\n|c");
    assert_eq!(markup_after("a\n|b\nc\n|d\ne", "dj"), "|a");
    assert_eq!(markup_after("|日\n|e\u{301}", "dd"), "|");
    assert_eq!(text_after("a\n|b\n|c", "ddu"), "a\nb\nc");
    assert_eq!(text_after("a\n|b\n|c", "ddp"), "a\nb\nc");
}

#[test]
fn multi_undo_is_one_step() {
    assert_eq!(text_after("|a b\n|c d", "dwu"), "a b\nc d");
}

#[test]
fn an_operator_that_changes_nothing_is_not_an_undo_step() {
    let cases = [
        ("ab\ncd\n", "<A-j>guw"),
        ("ab\ncd\n", "<A-j>viwu"),
        ("AB\nCD\n", "<A-j>gUw"),
        ("12\n34\n", "<A-j>g~w"),
        ("ab\ncd\n", "<A-j><lt><lt>"),
        ("ab\ncd\n", "<A-j>=="),
        ("ab\n\n\n", "j<A-j>>>"),
    ];
    // `u` must undo the `x`, and not a step of the operator.
    let adds_a_step = |&(text, keys): &(&str, &str)| {
        text_after(&format!("|{text}"), &format!("x{keys}u")) != text
    };
    let wrong: Vec<_> = cases.into_iter().filter(adds_a_step).collect();
    assert_eq!(wrong, []);
}

#[test]
fn an_operator_that_changes_text_at_one_cursor_is_one_undo_step() {
    assert_eq!(text_after("|ab\n|CD\n", "guw"), "ab\ncd\n");
    assert_eq!(text_after("|ab\n|CD\n", "guwu"), "ab\nCD\n");
    assert_eq!(text_after("|ab\n|\tcd\n", "<lt><lt>"), "ab\ncd\n");
    assert_eq!(text_after("|ab\n|\tcd\n", "<lt><lt>u"), "ab\n\tcd\n");
}

#[test]
fn an_operator_that_changes_nothing_moves_the_cursors() {
    assert_eq!(markup_after("|ab c|d", "guiw"), "|ab |cd");
    assert_eq!(markup_after("a|b\nc|d\n", "guiw"), "|ab\n|cd\n");
    assert_eq!(markup_after("a|b\nc|d\n", "=="), "|ab\n|cd\n");
    assert_eq!(markup_after("a|b\nc|d\n", "<lt><lt>"), "|ab\n|cd\n");
    // A cursor with no range goes away, as when the text changes.
    assert_eq!(
        markup_after("(a|b)\n(c|d)\ne|f\n", "gui("),
        "(|ab)\n(|cd)\nef\n"
    );
}

#[test]
fn overlapping_selections_merge() {
    let mut h = Harness::new("|a|bc");
    h.keys("vl");
    assert_eq!(cursor_count(&h), 1);
    h.keys("d");
    assert_eq!(h.text(), "");
}

#[test]
fn yank_paste_per_cursor() {
    assert_eq!(text_after("|one\n|two", "yiw$p"), "oneone\ntwotwo");
}

#[test]
fn paste_lines_at_each_cursor_without_a_final_line_break() {
    assert_eq!(markup_after("|a\n|b", "yyp"), "a\n|a\nb\n|b");
    assert_eq!(markup_after("|a\n|b", "yyP"), "|a\na\n|b\nb");
    assert_eq!(text_after("|a\n|b", "yy2p"), "a\na\na\nb\nb\nb");
    assert_eq!(text_after("|a\n|b\n", "yyp"), "a\na\nb\nb\n");
    assert_eq!(text_after("|a\n|b", "Vyp"), "a\na\nb\nb");
}

#[test]
fn pasted_lines_put_each_cursor_on_the_first_non_blank_char() {
    let text = "|  a\n|  b\n";
    assert_eq!(markup_after(text, "yyp"), "  a\n  |a\n  b\n  |b\n");
    assert_eq!(markup_after(text, "yyP"), "  |a\n  a\n  |b\n  b\n");
    assert_eq!(
        markup_after(text, "yy2p"),
        "  a\n  |a\n  a\n  b\n  |b\n  b\n"
    );
    assert_eq!(text_after(text, "yypx"), "  a\n  \n  b\n  \n");
    // The last line has no line break.
    assert_eq!(markup_after("|  a\n|  b", "yyp"), "  a\n  |a\n  b\n  |b");
    // One cursor has the same rule.
    assert_eq!(markup_after("|  a\n  b", "yyjp"), "  a\n  b\n  |a");
}

#[test]
fn paste_the_line_of_one_cursor_at_several() {
    assert_eq!(text_after("|a\nb", "yy<A-j>p"), "a\na\nb\na");
    assert_eq!(text_after("|x |y", "yyp"), "x y\nx y\nx y");
}

#[test]
fn a_yank_of_lines_at_several_cursors_ends_with_a_line_break() {
    let mut h = Harness::new("|a\n|b");
    h.keys("yy");
    let yank = h.app.editor.registers.get(None).expect("a yank");
    assert_eq!((yank.text.as_str(), yank.linewise), ("a\nb\n", true));
    assert_eq!(yank.parts, ["a\n", "b\n"]);
    h.keys("<Esc>ggP");
    assert_eq!(h.text(), "a\nb\na\nb");
}

#[test]
fn replace_and_toggle_case_at_each_cursor() {
    assert_eq!(text_after("|ab\n|cd", "rx"), "xb\nxd");
    assert_eq!(text_after("|ab\n|cd", "~"), "Ab\nCd");
}

#[test]
fn cursors_whose_edits_touch_stay_apart() {
    assert_eq!(markup_after("|a|ab", "rx"), "|x|xb");
    assert_eq!(markup_after("|a|a|ab", "~"), "A|A|A|b");
    assert_eq!(markup_after("|aab\n", "v<C-n>rx"), "|x|xb\n");
    assert_eq!(text_after("|aab\n", "v<C-n>rxiZ<Esc>"), "ZxZxb\n");
    assert_eq!(text_after("|aab\naab\n", "v<C-n>rxx"), "b\naab\n");
    assert_eq!(markup_after("|aab", "v<C-n>s)"), "|(a)|(a)b");
    assert_eq!(markup_after("(|a)(|b)", "cs)]"), "|[a]|[b]");
    assert_eq!(markup_after("(|a)(|b)", "ds)"), "|a|b");
    // The new text has another length than the old one.
    assert_eq!(markup_after("|yz\naab", "yejv<C-n>p"), "yz\ny|zy|zb");
    // Both lines go below the line of the two cursors.
    assert_eq!(markup_after("|x |y", "yyp"), "x y\n|x y\n|x y");
}

#[test]
fn cursors_whose_text_is_deleted_between_them_become_one() {
    assert_eq!(markup_after("|a|ab", "x"), "|b");
    assert_eq!(markup_after("|aab", "v<C-n>cq<Esc>"), "|qb");
}

#[test]
fn visual_replace_at_each_cursor() {
    assert_eq!(markup_after("|foo x foo", "<C-n><C-n>r-"), "|--- x |---");
    assert_eq!(markup_after("|ab\nx\n|cd\n", "Vr-"), "|--\nx\n|--\n");
    assert_eq!(text_after("|foo x foo", "<C-n><C-n>r-u"), "foo x foo");
}

#[test]
fn replace_and_toggle_case_drop_a_count_that_overlaps() {
    assert_eq!(text_after("|a|b|cd", "2rx"), "xxxx");
    assert_eq!(markup_after("|a|bcd", "3rx"), "xx|xd");
    assert_eq!(markup_after("|a|bcd", "2~"), "AB|cd");
    assert_eq!(markup_after("|a|b\n|cd", "2rx"), "x|x\nx|x");
}

#[test]
fn esc_collapses() {
    let mut h = Harness::new("|a\n|b");
    h.keys("<Esc>");
    assert_eq!(cursor_count(&h), 1);
    assert_eq!(h.mode(), Mode::Normal);
}

#[test]
fn alt_comma_removes_primary() {
    let mut h = Harness::new("|a\n|b\n|c");
    h.keys("<A-,>");
    assert_eq!(cursor_count(&h), 2);
}

#[test]
fn dot_repeat_with_multicursor() {
    assert_eq!(text_after("|a b c\n|d e f", "dw."), "c\nf");
}

#[test]
fn status_shows_cursor_count() {
    let mut h = Harness::new("|a\n|b\n|c");
    h.keys("");
    assert!(h.screen().contains("3 cursors"));
}

#[test]
fn multicursor_screen() {
    let mut h = Harness::with_size("|foo bar\nfoo baz\n", 40, 6);
    h.keys("<A-n>");
    h.assert_screen("p2_multicursor");
}

#[test]
fn join_at_each_cursor() {
    assert_eq!(text_after("|a\nb\n|c\nd", "J"), "a b\nc d");
}

#[test]
fn visual_line_operators_act_on_each_selection() {
    // `<C-n>` twice selects both `foo`.
    let cases = [(">", "\tfoo\nx\n\tfoo\ny\n"), ("J", "foo x\nfoo y\n")];
    for (key, after) in cases {
        let mut h = Harness::new("|foo\nx\nfoo\ny\n");
        h.keys(&format!("<C-n><C-n>{key}"));
        assert_eq!(h.text(), after, "{key}");
    }
    let mut h = Harness::new("    |foo\nx\n    foo\n");
    h.keys("<C-n><C-n><");
    assert_eq!(h.text(), "foo\nx\nfoo\n");
}

#[test]
fn visual_line_operators_merge_selections_that_share_lines() {
    let mut h = Harness::new("|foo foo\nx\n");
    h.keys("<C-n><C-n>J");
    assert_eq!(h.text(), "foo foo x\n");
}

#[test]
fn a_cursor_on_an_empty_line_is_drawn() {
    let mut h = Harness::new("ab\n|\ncd\n");
    h.keys("<A-j>");
    assert_eq!(h.markup(), "ab\n|\n|cd\n");
    let bg = h.app.editor.config.theme.secondary_cursor.bg;
    let screen = &h.app.backend().screen;
    let drawn = (0..80).any(|x| screen.get(x, 1).is_some_and(|cell| cell.style.bg == bg));
    assert!(drawn, "the cursor that is not primary");
}
