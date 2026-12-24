//! Dot repeat and macros.

use vibi::testing::harness::Harness;

#[track_caller]
fn case(before: &str, keys: &str, after: &str) {
    let mut h = Harness::new(before);
    h.keys(keys);
    assert_eq!(h.markup(), after, "{keys:?} on {before:?}");
}

#[test]
fn dot_repeats_dw() {
    case("|a b c d", "dw..", "|d");
}

#[test]
fn dot_repeats_x_with_count() {
    case("|abcdef", "2x.", "|ef");
}

#[test]
fn dot_with_new_count() {
    case("|a b c d e f", "d2w3.", "|f");
}

#[test]
fn dot_repeats_ciw_with_text() {
    case("|foo foo foo", "ciwbar<Esc>w.w.", "bar bar ba|r");
}

#[test]
fn dot_repeats_insert_session_o() {
    case("|a", "ox<Esc>.", "a\nx\n|x\n");
}

#[test]
fn dot_repeats_paste_and_join() {
    case("|a\nb\nc\nd", "J.", "a b| c\nd");
}

#[test]
fn motions_and_undo_do_not_replace_the_repeat() {
    case("|a b c d", "dwwu.", "|b c d");
}

#[test]
fn macro_record_and_replay() {
    case("|1\n2\n3", "qaA!<Esc>jq@a", "1!\n2!\n|3");
    case("|1\n2\n3\n4", "qaA!<Esc>jq2@a", "1!\n2!\n3!\n|4");
}

#[test]
fn at_at_replays_last_macro() {
    case("|1\n2\n3\n4", "qbA.<Esc>jq@b@@", "1.\n2.\n3.\n|4");
}

#[test]
fn macro_with_count_stops_on_failure() {
    case("|a\nb\nc\n", "qqx<Esc>jq9@q", "\n\n|\n");
}

#[test]
fn recording_shows_in_status() {
    let mut h = Harness::new("|a");
    h.keys("qz");
    assert!(h.screen().contains("recording @z"));
    h.keys("q");
    assert!(!h.screen().contains("recording"));
}

#[test]
fn at_colon_repeats_ex_command() {
    case("|a\nb\nc\nd", ":2<CR>j@:", "a\n|b\nc\nd");
}

#[test]
fn dot_does_not_repeat_a_switch_to_an_edited_buffer() {
    let mut h = Harness::new("|abcd");
    h.keys("x:enew<CR>iz<Esc>x<C-^>.");
    assert_eq!(h.text(), "cd");
}
