//! Native surround: `s`, `ss`, `S`, `ds`, `cs` and visual `s` and `S`.

use vibi::editor::mode::Mode;
use vibi::testing::harness::Harness;

#[track_caller]
fn text_after(before: &str, keys: &str) -> String {
    let mut h = Harness::new(before);
    h.keys(keys);
    h.text()
}

#[test]
fn siw_paren() {
    let mut h = Harness::new("|foo bar");
    h.keys("siw)");
    assert_eq!(h.text(), "(foo) bar");
    assert_eq!(h.markup(), "|(foo) bar");
    assert_eq!(text_after("f|oo bar", "siwb"), "(foo) bar");
}

#[test]
fn siw_open_paren_adds_spaces() {
    assert_eq!(text_after("|foo bar", "siw("), "( foo ) bar");
    assert_eq!(text_after("|foo bar", "siw{"), "{ foo } bar");
    assert_eq!(text_after("|foo bar", "siw]"), "[foo] bar");
}

#[test]
fn s_with_motion() {
    assert_eq!(text_after("|foo bar", "s$'"), "'foo bar'");
    assert_eq!(text_after("|foo bar", "sw*"), "*foo* bar");
}

#[test]
fn ss_quote() {
    assert_eq!(text_after("  foo |bar\nx", "ss\""), "  \"foo bar\"\nx");
}

#[test]
fn ys_is_not_a_surround() {
    // `ys` cancels: `y` then `s` forms no command, so `s` is not run.
    let mut h = Harness::new("|foo bar");
    h.keys("ys");
    assert_eq!(h.mode(), Mode::Normal);
    h.keys("w");
    assert_eq!(h.markup(), "foo |bar");
}

#[test]
fn ds_quote() {
    let mut h = Harness::new("say \"h|i\" now");
    h.keys("ds\"");
    assert_eq!(h.markup(), "say |hi now");
}

#[test]
fn ds_paren_variants() {
    assert_eq!(text_after("f(a|b)", "ds)"), "fab");
    assert_eq!(text_after("f( a|b )", "ds("), "fab");
    assert_eq!(text_after("f( a|b )", "ds)"), "f ab ");
}

#[test]
fn ds_nested_innermost() {
    assert_eq!(text_after("((a|))", "ds("), "(a)");
    assert_eq!(text_after("[{a|}]", "dsB"), "[a]");
}

#[test]
fn ds_without_pair_fails() {
    let mut h = Harness::new("a|b");
    h.keys("ds)");
    assert_eq!(h.text(), "ab");
}

#[test]
fn cs_quote_to_paren() {
    assert_eq!(text_after("\"h|i\"", "cs\")"), "(hi)");
    assert_eq!(text_after("\"h|i\"", "cs\"("), "( hi )");
    assert_eq!(text_after("( h|i )", "cs('"), "'hi'");
}

#[test]
fn cs_tag() {
    assert_eq!(text_after("<a>h|i</a>", "cst\""), "\"hi\"");
    assert_eq!(
        text_after("\"h|i\"", "cs\"tdiv class=\"x\"<CR>"),
        "<div class=\"x\">hi</div>"
    );
}

#[test]
fn s_tag_prompt() {
    let mut h = Harness::new("|foo bar");
    h.keys("siwt");
    assert!(h.screen().contains('<'));
    h.keys("b<CR>");
    assert_eq!(h.text(), "<b>foo</b> bar");
}

#[test]
fn visual_capital_s_bracket() {
    assert_eq!(text_after("|foo bar", "veS]"), "[foo] bar");
    assert_eq!(text_after("|foo\nbar", "VS\""), "\"foo\"\nbar");
}

#[test]
fn visual_s_surrounds_and_returns_to_normal() {
    let mut h = Harness::new("|foo bar");
    h.keys("ves\"");
    assert_eq!(h.text(), "\"foo\" bar");
    assert_eq!(h.mode(), Mode::Normal);
    assert_eq!(text_after("|foo\nbar", "Vs)"), "(foo)\nbar");
    assert_eq!(text_after("|foo bar", "ves("), "( foo ) bar");
}

#[test]
fn visual_s_does_not_change() {
    let mut h = Harness::new("|foo bar");
    h.keys("ves");
    assert_eq!(h.text(), "foo bar");
    assert_ne!(h.mode(), Mode::Insert);
    // `<Esc>` drops the pending `s`; the selection stays.
    h.keys("<Esc>");
    assert_eq!(h.text(), "foo bar");
    assert!(matches!(h.mode(), Mode::Visual(_)));
}

#[test]
fn visual_s_surrounds_each_selection() {
    let mut h = Harness::new("|foo x foo");
    h.keys("<C-n><C-n>s'");
    assert_eq!(h.text(), "'foo' x 'foo'");
    assert_eq!(h.mode(), Mode::Normal);
}

#[test]
fn visual_s_surrounds_a_line_with_several_cursors_once() {
    assert_eq!(text_after("|foo |foo foo", "VS("), "( foo foo foo )");
    assert_eq!(text_after("|foo |foo\n|bar", "Vs]"), "[foo foo]\n[bar]");
    assert_eq!(text_after("|a\n|b\nc", "VjS)"), "(a\nb\nc)");
    assert_eq!(text_after("|a |b", "VStb<CR>"), "<b>a b</b>");
    assert_eq!(text_after("|a |b", "VS)u"), "a b");
}

#[test]
fn visual_s_surrounds_each_line_of_a_block() {
    assert_eq!(text_after("|abc\nabc\n", "<C-v>jlS)"), "(ab)c\n(ab)c\n");
    assert_eq!(text_after("|abc\nabc\n", "<C-v>jls("), "( ab )c\n( ab )c\n");
    assert_eq!(
        text_after("|ab\nabcd\n", "<C-v>j$S\""),
        "\"ab\"\n\"abcd\"\n"
    );
    assert_eq!(
        text_after("|abc\nabc\n", "<C-v>jlSt b<CR>"),
        "<b>ab</b>c\n<b>ab</b>c\n"
    );
    // A line without text in the block gets no pair.
    assert_eq!(text_after("|ab\n\nab\n", "<C-v>jjS)"), "(a)b\n\n(a)b\n");
    assert_eq!(text_after("a|b\nx\nab\n", "<C-v>jjS)"), "a(b)\nx\na(b)\n");
}

#[test]
fn visual_s_on_a_block_is_one_undo_step_and_keeps_one_cursor() {
    let mut h = Harness::new("abc\na|bc\n");
    h.keys("<C-v>khS)");
    assert_eq!(h.markup(), "|(ab)c\n(ab)c\n");
    h.keys("u");
    assert_eq!(h.text(), "abc\nabc\n");
    h.keys("gg<C-v>jlStb<CR>");
    assert_eq!(h.markup(), "|<b>ab</b>c\n<b>ab</b>c\n");
}

#[test]
fn visual_s_on_a_block_without_text_does_nothing() {
    for (before, keys) in [
        ("one\n|\ntwo\n", "<C-v>S\""),
        ("one\n|\ntwo\n", "<C-v>s("),
        ("one\n\n|\ntwo\n", "<C-v>koS)"),
        ("one\n|\ntwo\n", "<C-v>St"),
        ("|", "<C-v>S\""),
    ] {
        let mut h = Harness::new(before);
        h.keys(keys);
        assert_eq!(h.markup(), before, "{keys}");
        assert_eq!(h.mode(), Mode::Normal, "{keys}");
    }
}

#[test]
fn surround_multicursor() {
    assert_eq!(text_after("|foo\n|bar", "siw\""), "\"foo\"\n\"bar\"");
    assert_eq!(text_after("(|a) (|b)", "ds("), "a b");
    assert_eq!(text_after("'|a' '|b'", "cs'\""), "\"a\" \"b\"");
}

#[test]
fn surround_multicursor_in_nested_pairs() {
    assert_eq!(text_after("(|a\n(|b) c)", "ds("), "a\nb c");
    assert_eq!(text_after("(|a\n(|b) c)", "cs(["), "[ a\n[ b ] c ]");
    assert_eq!(text_after("(|a\n(|b) c)", "cs)]u"), "(a\n(b) c)");
    assert_eq!(text_after("( |a ( |b ) )", "ds("), "a b");
    assert_eq!(text_after("((|a) |b)", "cs)]"), "[[a] b]");
    assert_eq!(text_after("[|a [|b [|c]]]", "dsr"), "a b c");
    assert_eq!(text_after("{|a {|b} {|c}}", "dsB"), "a b c");
    assert_eq!(text_after("<|a <|b>>", "cs>)"), "(a (b))");
    assert_eq!(text_after("<a>|日<b>|y</b></a>", "dst"), "日y");
    assert_eq!(text_after("(|a (|b))", "cs)tb<CR>"), "<b>a <b>b</b></b>");
}

#[test]
fn surround_in_nested_pairs_puts_each_cursor_on_its_delimiter() {
    let mut h = Harness::new("(|a\n(|b) c)");
    h.keys("cs)]");
    assert_eq!(h.markup(), "|[a\n|[b] c]");
}

#[test]
fn surround_is_one_undo_step() {
    assert_eq!(text_after("|foo\n|bar", "siw\"u"), "foo\nbar");
}

#[test]
fn surround_dot_repeat() {
    assert_eq!(text_after("|foo bar", "siw\"W."), "\"foo\" \"bar\"");
    assert_eq!(text_after("'|a' 'b'", "ds'W."), "a b");
}

#[test]
fn s_surrounds_a_text_object() {
    assert_eq!(text_after("fo|o bar", "saw)"), "(foo) bar");
    assert_eq!(text_after("fo|o bar", "saw("), "( foo ) bar");
    assert_eq!(text_after("fo|o bar", "siw\""), "\"foo\" bar");
    assert_eq!(text_after("(a |b)", "sib]"), "([a b])");
}

#[test]
fn s_surrounds_a_motion_and_repeats() {
    assert_eq!(text_after("|foo bar", "s$'"), "'foo bar'");
    assert_eq!(text_after("|foo\nbar", "saw)j."), "(foo)\n(bar)");
}

#[test]
fn ss_and_capital_s_surround_the_line() {
    assert_eq!(text_after("  fo|o\nbar", "ss)"), "  (foo)\nbar");
    assert_eq!(text_after("  fo|o\nbar", "S)"), "  (foo)\nbar");
    assert_eq!(text_after("|a\nb\nc", "2S\""), "\"a\nb\"\nc");
}

#[test]
fn s_no_longer_substitutes() {
    assert_eq!(text_after("|foo", "s<Esc>"), "foo");
}
