//! Visual `p` and `P`: a register in the place of the selection. The kind
//! of the selection (chars, lines, block) and of the yank both count.

use vibi::testing::harness::Harness;

#[track_caller]
fn case(before: &str, keys: &str, after: &str) {
    let mut h = Harness::new(before);
    h.keys(keys);
    assert_eq!(h.markup(), after, "{keys:?} on {before:?}");
}

#[test]
fn chars_over_lines_stay_on_a_line_of_their_own() {
    case("|foo\nbar\nbaz\n", "yiwjVp", "foo\n|foo\nbaz\n");
    case("|foo\nbar\nbaz\n", "yiwjVP", "foo\n|foo\nbaz\n");
    case("|foo\nbar\n", "yiwjVp", "foo\n|foo\n");
    case("|foo\nbar\nbaz\n", "yiwjVjp", "foo\n|foo\n");
    case("  |foo\nbar\nbaz\n", "0yejVp", "  foo\n  |foo\nbaz\n");
    // A yank of two lines of chars gives two lines.
    case("f|oo\nbar\nbaz\n", "vjyjVp", "foo\n|oo\nba\nbaz\n");
}

#[test]
fn a_last_line_without_a_line_break_still_has_none() {
    case("|foo\nbar", "yiwjVp", "foo\n|foo");
    case("|foo\nbar\nbaz", "yiwjVjp", "foo\n|foo");
    case("|foo\nbar", "yyjVp", "foo\n|foo");
    case("|foo", "yyVp", "|foo");
}

#[test]
fn lines_over_chars_split_the_line() {
    case("|foo\nbar\nbaz\n", "yyjlvp", "foo\nb\n|foo\nr\nbaz\n");
    case("|  foo\nbar\n", "yyjvp", "  foo\n\n  |foo\nar\n");
    case("|foo\n\nbaz\n", "yyjvp", "foo\n\n|foo\nbaz\n");
}

#[test]
fn a_count_repeats_the_text() {
    case("|foo\nbar\nbaz\n", "yiwjV2p", "foo\n|foo\nfoo\nbaz\n");
    case("|foo\nbar\nbaz\n", "yyjV2p", "foo\n|foo\nfoo\nbaz\n");
    case("|foo\nbar\nbaz\n", "yiwjv2p", "foo\nfoofo|oar\nbaz\n");
    case("|foo\nbar\nbaz", "yyjV2p", "foo\n|foo\nfoo\nbaz");
}

#[test]
fn the_old_text_goes_to_the_register_with_its_kind() {
    // The next `p` puts the old line below, and the next `Vp` puts it back.
    case("|foo\nbar\nbaz\n", "yiwjVpp", "foo\nfoo\n|bar\nbaz\n");
    case("|foo\nbar\nbaz\n", "yiwjVpjVp", "foo\nfoo\n|bar\n");
    case("|foo\nbar\nbaz\n", "yiwjviwpVp", "foo\n|bar\nbaz\n");
}

#[test]
fn each_cursor_replaces_its_own_selection() {
    case("|foo\nx\n|bar\ny\n", "yiwjVp", "foo\n|foo\nbar\n|bar\n");
    case("|foo\nx\n|bar\ny\n", "yiwjvp", "foo\nfo|o\nbar\nba|r\n");
    case("|a x\n|b y\n", "yiwwvp", "a |a\nb |b\n");
    // The yank of one cursor goes to all of them. The lines touch.
    case("|foo\nx\ny\n", "yiwj<A-j>Vp", "foo\n|foo\n|foo\n");
}

#[test]
fn each_line_of_a_block_gets_the_text() {
    case("|X abc\nabdef\n", "yiww<C-v>jlp", "X |Xc\nabXf\n");
    case("|X abc\nabdef\n", "yiww<C-v>jl2p", "X X|Xc\nabXXf\n");
    case(
        "|foo\nbar\n\nbaz\n",
        "yiwj<C-v>jjp",
        "foo\nfo|oar\nfoo\nfooaz\n",
    );
    // The text of a block has a line break, so it goes in only once.
    case(
        "|X\nabc\nabd\n",
        "yiwj<C-v>jlpgg<C-v>p",
        "ab\na|b\nXc\nXd\n",
    );
}

#[test]
fn lines_over_a_block_go_below_it() {
    case(
        "|foo\nbar\nbaz\nqux\n",
        "yyj<C-v>jp",
        "foo\nar\naz\n|foo\nqux\n",
    );
    case("|foo\nbar\nbaz", "yyj<C-v>j2p", "foo\nar\naz\n|foo\nfoo");
    case("|foo\nbar\nbaz", "yyj<C-v>jllp", "foo\n\n\n|foo");
}

#[test]
fn visual_p_is_one_undo_step() {
    for keys in ["yiwjVpu", "yyjlvpu", "yyj<C-v>jpu", "yiwj<C-v>jpu"] {
        let mut h = Harness::new("|foo\nbar\nbaz\n");
        h.keys(keys);
        assert_eq!(h.text(), "foo\nbar\nbaz\n", "{keys}");
    }
}
