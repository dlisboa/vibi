//! Text objects with operators (`diw`, `ci(`) and in visual mode (`vi"`).

use vibi::editor::mode::{Mode, VisualKind};
use vibi::testing::harness::Harness;

#[track_caller]
fn case(before: &str, keys: &str, after: &str) {
    let mut h = Harness::new(before);
    h.keys(keys);
    assert_eq!(h.markup(), after, "{keys:?} on {before:?}");
}

#[test]
fn words() {
    case("foo b|ar baz", "diw", "foo | baz");
    case("foo b|ar baz", "daw", "foo |baz");
    case("foo b|ar", "daw", "fo|o");
    case("foo|   bar", "diw", "foo|bar");
    case("foo|   bar", "daw", "fo|o");
    case("|a b c d", "d3iw", "| c d");
    case("|a b c d", "d2aw", "|c d");
    case("a.b|.c d", "diW", "| d");
}

#[test]
fn aw_keeps_the_indent_of_the_line() {
    case("x\n    |foo\ny\n", "daw", "x\n   | \ny\n");
    case("\t|foo\n", "daW", "|\t\n");
    case("  |foo\n", "vawd", " | \n");
    case("  |foo\n", "cawX<Esc>", "  |X\n");
    case("  |foo bar\n", "2daw", " | \n");
    case("  |a.b\n", "2daw", "  |b\n");
    case("  |foo\n  |bar\n", "daw", " | \n | \n");
    // Not the indent: the blanks are between two words.
    case("  foo |bar\n", "daw", "  fo|o\n");
    // On the indent, the indent is the object, with the word after it.
    case("|  foo\n", "daw", "|\n");
}

#[test]
fn a_count_from_blanks_takes_blanks_with_their_word() {
    case("|  foo  bar  baz qux", "2daw", "|  baz qux");
    case("|  foo  bar  baz qux", "3daw", "| qux");
    case("|  foo  bar  baz qux", "9daw", "|");
    case("a|  b  c  d", "2daw", "a|  d");
    case("a | b  c  d\nx", "3daw", "|a\nx");
    case("|\t日本  語 x", "2daw", "| x");
    case("|  a.b  c", "2daW", "|");
    case("|  foo  bar  baz", "v2awd", "|  baz");
}

#[test]
fn a_count_takes_each_word_without_blanks_between() {
    case("|foo.bar baz", "2daw", "|bar baz");
    case("|foo.bar baz", "3daw", "|baz");
    case("a|  b.c  d", "2daw", "a|c  d");
    case("a|  b.c  d", "3daw", "a|d");
    case("x  |foo.bar", "2daw", "x|bar");
    case("x  |foo.bar", "3daw", "|x");
}

#[test]
fn a_count_of_words_at_each_cursor() {
    case("|  a  b  c\n|  d  e  f", "2daw", "|  c\n|  f");
}

#[test]
fn sentences() {
    case("One. Tw|o three. Four.", "dis", "One. | Four.");
    case("One. Tw|o three. Four.", "das", "One. |Four.");
}

#[test]
fn paragraphs() {
    case("a\n|b\n\nc\n", "dip", "|\nc\n");
    case("a\n|b\n\nc\n", "dap", "|c\n");
    case("a\n\n|\n\nb", "dip", "a\n|b");
}

#[test]
fn pairs() {
    case("f(a, |b)", "di(", "f(|)");
    case("f(a, |b)", "da(", "|f");
    case("f(a, |b)", "dib", "f(|)");
    case("x[1|2]", "di]", "x[|]");
    case("{ a |b }", "diB", "{|}");
    case("<a|b>", "di<", "<|>");
}

#[test]
fn ci_paren_from_outside_on_line() {
    case("|foo(bar)", "ci(x<Esc>", "foo(|x)");
}

#[test]
fn count_a_paren_outer() {
    case("((a|b))", "d2i(", "(|)");
    case("f(g(|x))", "d2a(", "|f");
}

#[test]
fn multiline_pair_inner_is_whole_lines() {
    case("f(\n    |a\n    b\n)", "di(", "f(\n|)");
}

#[test]
fn quotes() {
    case("say \"he|llo\" now", "di\"", "say \"|\" now");
    case("say \"he|llo\" now", "da\"", "say |now");
    case("|x = 'abc'", "ci'z<Esc>", "x = '|z'");
    case("a \"b\\\"|c\" d", "di\"", "a \"|\" d");
    case("`|x`", "da`", "|");
}

#[test]
fn tags() {
    case("<a><b>t|xt</b></a>", "dit", "<a><b>|</b></a>");
    case("<a><b>t|xt</b></a>", "dat", "<a>|</a>");
    case("<a><b>t|xt</b></a>", "d2it", "<a>|</a>");
    case(
        "<div class=\"x\">a|b</div>",
        "dit",
        "<div class=\"x\">|</div>",
    );
}

#[test]
fn visual_text_objects() {
    let mut h = Harness::new("say \"he|llo\" now");
    h.keys("vi\"");
    assert_eq!(h.mode(), Mode::Visual(VisualKind::Char));
    h.keys("d");
    assert_eq!(h.text(), "say \"\" now");
    let mut h = Harness::new("a\n|b\n\nc");
    h.keys("vip");
    assert_eq!(h.mode(), Mode::Visual(VisualKind::Line));
    h.keys("d");
    assert_eq!(h.text(), "\nc");
}

#[test]
fn yank_text_object_keeps_cursor_at_start() {
    case("foo b|ar baz", "yiwP", "foo ba|rbar baz");
}

#[test]
fn textobject_on_empty_buffer_does_nothing() {
    for keys in ["diw", "daw", "dip", "di(", "di\"", "dit", "dis"] {
        let mut h = Harness::new("|");
        h.keys(keys);
        assert_eq!(h.text(), "", "{keys}");
    }
}
