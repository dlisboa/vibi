//! Ex ranges and the line commands :d :y :m :t :j :> :< :normal :g :v.

use vibi::testing::harness::Harness;

#[track_caller]
fn case(before: &str, keys: &str, after: &str) {
    let mut h = Harness::new(before);
    h.keys(keys);
    assert_eq!(h.markup(), after, "{keys:?} on {before:?}");
}

#[test]
fn delete_ranges() {
    case("|a\nb\nc\nd\n", ":2,3d<CR>", "a\n|d\n");
    case("|a\nb\nc\nd\n", ":%d<CR>", "|");
    case("a\n|b\nc\nd\n", ":.,$d<CR>", "|a\n");
    case("a\n|b\nc\nd\n", ":.,.+1d<CR>", "a\n|d\n");
    case("a\nb\nc\n|d\n", ":-2d<CR>", "a\n|c\nd\n");
    case("|a\nb\nc\nd\n", ":3,1d<CR>", "|d\n");
}

#[test]
fn range_marks_and_patterns() {
    case("a\n|b\nc\nd\n", "majjmb:'a,'bd<CR>", "|a\n");
    case("|a\nfoo\nb\nbar\n", ":/foo/,/bar/d<CR>", "|a\n");
    case("|a\nb\nc\nd\n", ":2;+1d<CR>", "a\n|d\n");
}

#[test]
fn visual_range() {
    case("|a\nb\nc\nd\n", "Vj:d<CR>", "|c\nd\n");
}

#[test]
fn goto_range_and_errors() {
    case("|a\nb\nc\n", ":$<CR>", "a\nb\n|c\n");
    let mut h = Harness::new("|a\n");
    h.keys(":'zd<CR>");
    assert_eq!(h.message().as_deref(), Some("E20: Mark not set"));
    h.keys(":/nope/d<CR>");
    assert_eq!(
        h.message().as_deref(),
        Some("E486: Pattern not found: nope")
    );
}

#[test]
fn a_mark_name_can_be_any_char() {
    for keys in [":'é<CR>", ":'éd<CR>", ":'日,$d<CR>", ":1,'👍d<CR>"] {
        let mut h = Harness::new("|a\nb\n");
        h.keys(keys);
        assert_eq!(h.message().as_deref(), Some("E20: Mark not set"), "{keys}");
        assert_eq!(h.markup(), "|a\nb\n", "{keys}");
    }
}

#[test]
fn yank_and_put_lines() {
    let mut h = Harness::new("|a\nb\nc\n");
    h.keys(":2y<CR>Gp");
    assert_eq!(h.text(), "a\nb\nc\nb\n");
    let mut h = Harness::new("|a\nb\n");
    h.keys(":1d x<CR>\"xp");
    assert_eq!(h.text(), "b\na\n");
}

#[test]
fn move_and_copy() {
    case("|a\nb\nc\n", ":1m$<CR>", "b\nc\n|a\n");
    case("|a\nb\nc\n", ":3m0<CR>", "|c\na\nb\n");
    case("|a\nb\nc\n", ":1t.<CR>", "a\n|a\nb\nc\n");
    case("|a\nb\nc\n", ":1,2co$<CR>", "a\nb\nc\na\n|b\n");
}

#[test]
fn join_and_shift() {
    case("|a\nb\nc\n", ":1,3j<CR>", "a b| c\n");
    case("|a\nb\n", ":%><CR>", "\t|a\n\tb\n");
    case("|a\nb\n", ":set et<CR>:%><CR>", "    |a\n    b\n");
    case("    |a\n", ":<lt><CR>", "|a\n");
}

#[test]
fn normal_command() {
    case("|a\nb\nc\n", ":%norm A;<CR>", "a;\nb;\nc|;\n");
    case("|a\nb\n", ":norm! x<CR>", "|\nb\n");
}

#[test]
fn global_and_vglobal() {
    case("|a1\nb\na2\nc\n", ":g/a/d<CR>", "b\n|c\n");
    case("|a1\nb\na2\nc\n", ":v/a/d<CR>", "a1\n|a2\n");
    case("|a1\nb\na2\nc\n", ":g!/a/d<CR>", "a1\n|a2\n");
    case("|x\nx\nx\n", ":g/x/d<CR>", "|");
    case("|a\nb\nc\n", ":g/^/m0<CR>", "|c\nb\na\n");
    case("|ab\ncb\n", ":g/b/s/b/X/<CR>", "aX\n|cX\n");
    case("|a\nb\n", ":g/./norm Ax<CR>", "ax\nb|x\n");
}

#[test]
fn global_is_one_undo() {
    let mut h = Harness::new("|a1\nb\na2\n");
    h.keys(":g/a/d<CR>u");
    assert_eq!(h.text(), "a1\nb\na2\n");
}
