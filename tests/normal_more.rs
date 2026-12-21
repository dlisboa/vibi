//! The rest of the normal-mode commands: paragraph and sentence motions,
//! H M L, case and indent operators, replace mode, <C-a>, marks, jumps.

use vibi::editor::mode::Mode;
use vibi::testing::harness::Harness;

#[track_caller]
fn case(before: &str, keys: &str, after: &str) {
    let mut h = Harness::new(before);
    h.keys(keys);
    assert_eq!(h.markup(), after, "{keys:?} on {before:?}");
}

#[test]
fn paragraph_motions() {
    case("|a\nb\n\nc\n\nd", "}", "a\nb\n|\nc\n\nd");
    case("|a\nb\n\nc\n\nd", "2}", "a\nb\n\nc\n|\nd");
    case("a\n\nb\n|c", "{", "a\n|\nb\nc");
    case("|a\nb\n\nc", "d}", "|\nc");
}

#[test]
fn sentence_motions() {
    case("|One. Two. Three.", ")", "One. |Two. Three.");
    case("One. Two. |Three.", "(", "One. |Two. Three.");
}

#[test]
fn screen_motions() {
    let text: String = (1..=50)
        .map(|i| format!("l{i}\n"))
        .collect::<Vec<_>>()
        .concat();
    let mut h = Harness::with_size(&format!("|{text}"), 20, 12);
    let line = |h: &Harness| {
        h.app
            .editor
            .current()
            .1
            .text
            .char_to_line(h.app.editor.current().0.cursors.primary().pos)
    };
    h.keys("L");
    assert_eq!(
        line(&h),
        5,
        "L stops scrolloff (4 on 10 rows) above the bottom row"
    );
    h.keys("M");
    assert_eq!(line(&h), 4);
    h.keys("20GH");
    assert_eq!(line(&h), 18, "H stops scrolloff below the top row");
}

#[test]
fn word_end_back_and_last_non_blank_and_column() {
    case("foo bar b|az", "ge", "foo ba|r baz");
    case("a.b c|d", "gE", "a.|b cd");
    case("|ab  \nc", "g_", "a|b  \nc");
    case("|abcdef", "4|", "abc|def");
}

#[test]
fn tilde_and_case_operators() {
    case("|abc", "~", "A|bc");
    case("|abc", "2~", "AB|c");
    case("foo |bar", "gUiw", "foo |BAR");
    case("|FOO bar", "guw", "|foo bar");
    case("|aBc\nd", "g~~", "|AbC\nd");
    case("|abc\nd", "gUU", "|ABC\nd");
    case("|abc\nd", "gUgU", "|ABC\nd");
}

#[test]
fn indent_operators() {
    case("|a\nb", ">>", "\t|a\nb");
    case("|a\nb\nc", "2>>", "\t|a\n\tb\nc");
    case("|a\nb", ">j", "\t|a\n\tb");
    case("      |a", "<<", "  |a");
    case("\t|a", "<<", "|a");
    case("|a\n\nb", ">2j", "\t|a\n\n\tb");
    case("|a\nb", "Vj>", "\t|a\n\tb");
    case("|a\nb", ":set et<CR>>>", "    |a\nb");
}

#[test]
fn reindent_operator() {
    case("  a\n|b\n      c", "=j", "  a\n  |b\n  c");
}

#[test]
fn join_without_spaces() {
    case("|a\n  b", "gJ", "a|  b");
}

#[test]
fn replace_mode() {
    let mut h = Harness::new("|abcd");
    h.keys("Rxy");
    assert_eq!(h.mode(), Mode::Replace);
    assert!(h.screen().contains("REP"));
    h.keys("z<Esc>");
    assert_eq!(h.markup(), "xy|zd");
    let mut h = Harness::new("|ab");
    h.keys("Rxyz<Esc>");
    assert_eq!(h.markup(), "xy|z");
}

#[test]
fn replace_backspace_restores() {
    case("|abcd", "Rxyz<BS><BS><Esc>", "|xbcd");
    case("|ab", "Rxyz<BS><Esc>", "x|y");
}

#[test]
fn replace_is_one_undo() {
    case("|abcd", "Rxy<Esc>u", "|abcd");
}

#[test]
fn ctrl_a_and_ctrl_x() {
    case("x = |9;", "<C-a>", "x = 1|0;");
    case("|x = 9;", "5<C-x>", "x = |4;");
    case("|v -3", "<C-a>", "v -|2");
    case("|v -1", "2<C-a>", "v |1");
    case("|0xff", "<C-a>", "0x10|0");
    case("|abc", "<C-a>", "|abc");
}

#[test]
fn gi_inserts_at_last_insert_position() {
    case("|abc\ndef", "aX<Esc>jgiY<Esc>", "aX|Ybc\ndef");
}

#[test]
fn ga_shows_char_code() {
    let mut h = Harness::new("|a");
    h.keys("ga");
    assert_eq!(h.message().as_deref(), Some("<a> 97, Hex 61, Oct 141"));
}

#[test]
fn insert_ctrl_r_and_ctrl_o() {
    case("|foo", "yiwA <C-r>\"<Esc>", "foo fo|o");
    case("|abc def", "A!<C-o>0X<Esc>", "|Xabc def!");
}

#[test]
fn marks_jump_and_survive_edits_above() {
    case("a\nb\n|c\nd", "magg'a", "a\nb\n|c\nd");
    case("a\nb\n  c|d", "mbgg`b", "a\nb\n  c|d");
    case("a\nb\n|c", "maggOnew<Esc>'a", "new\na\nb\n|c");
    case("a\nb\n|c\nd", "maggd'a", "|d");
}

#[test]
fn backtick_backtick_and_last_change() {
    case("|a\nb\nc", "G''", "|a\nb\nc");
    case("ab|c\nd", "xG`.", "a|b\nd");
}

#[test]
fn unknown_mark_is_an_error() {
    let mut h = Harness::new("|a");
    h.keys("'q");
    assert_eq!(h.message().as_deref(), Some("E20: Mark not set"));
}

#[test]
fn jumplist_back_and_forward() {
    let mut h = Harness::new("|a\nb\nc\nd\ne");
    h.keys("G");
    h.keys("gg");
    h.keys("<C-o>");
    assert_eq!(h.markup(), "a\nb\nc\nd\n|e");
    h.keys("<C-o>");
    assert_eq!(h.markup(), "|a\nb\nc\nd\ne");
    h.keys("<C-i>");
    assert_eq!(h.markup(), "a\nb\nc\nd\n|e");
}
