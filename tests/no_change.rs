//! An edit that does not change the text makes no undo step, so the next
//! `u` undoes a change that you can see. Vim makes a step. `.` repeats such
//! an edit, as in Vim.

use vibi::testing::harness::Harness;

#[track_caller]
fn case(before: &str, keys: &str, after: &str) {
    let mut h = Harness::new(before);
    h.keys(keys);
    assert_eq!(h.markup(), after, "{keys:?} on {before:?}");
}

/// Each command of `keys` leaves the text as it is after `x`. `u` must thus
/// undo the `x`.
#[track_caller]
fn undoes_the_x(before: &str, keys: &str) {
    let mut h = Harness::new(before);
    let text = h.text();
    let after_x = h.keys("x").text();
    assert_eq!(h.keys(keys).text(), after_x, "{keys:?} changes the text");
    assert_eq!(h.keys("u").text(), text, "x{keys}u on {before:?}");
}

#[test]
fn r_with_the_same_char() {
    undoes_the_x("|abc\n", "rb");
    undoes_the_x("|abbc\n", "2rb");
    undoes_the_x("|abcd\n", "vrb");
    undoes_the_x("|abbd\nbb\n", "<C-v>ljrb");
    undoes_the_x("|abc\n", "Rbc<Esc>");
}

#[test]
fn case_commands_on_text_that_has_the_case() {
    undoes_the_x("|abcd\n", "<C-v>lu");
    undoes_the_x("|a1\n", "~");
    undoes_the_x("|a1\n", "v~");
    undoes_the_x("|abcd\n", "vlu");
    undoes_the_x("|abcd\n", "guw");
}

#[test]
fn other_commands_that_put_the_same_text() {
    undoes_the_x("|abc de\n", "yiwviwp");
    undoes_the_x("|abc\n", ":s/b/b/<CR>");
    undoes_the_x("|abc\nde\n", ":%!cat<CR>");
    undoes_the_x("|a0x0\n", "<C-x>");
    undoes_the_x("|a(b)\n", "cs))");
    undoes_the_x("|abc\n", "gqq");
}

#[test]
fn commands_that_find_no_text() {
    undoes_the_x("|a\n", "cc<Esc>");
    undoes_the_x("|a", "dd");
}

#[test]
fn one_change_is_enough_for_an_undo_step() {
    case("|1b |ab\n", "~", "1|b A|b\n");
    case("|1b |ab\n", "~u", "|1b |ab\n");
    case("|xab\nbb\n", "x<C-v>jrbu", "ab\n|bb\n");
    case("|abc\nde\n", ":%s/[bd]/b/<CR>u", "|abc\nde\n");
}

#[test]
fn an_edit_without_a_change_keeps_the_redo() {
    case("|abc\n", "xura<C-r>", "|bc\n");
}

#[test]
fn an_edit_without_a_change_does_not_modify_the_buffer() {
    let mut h = Harness::new("|abc\n");
    h.keys("ra");
    assert!(!h.app.editor.current().1.is_modified());
    h.keys("rb");
    assert!(h.app.editor.current().1.is_modified());
}

#[test]
fn the_cursor_moves_as_with_a_change() {
    case("|1b\n", "~", "1|b\n");
    case("|aab\n", "2ra", "a|ab\n");
    case("|abc\n", "Rab<Esc>", "a|bc\n");
}

#[test]
fn dot_repeats_an_edit_that_changed_nothing() {
    case("|xa b\n", "xraw.", "a |a\n");
    case("|x1 a\n", "x~w.", "1 |A\n");
    case("|xab AB\n", "xguww.", "ab |ab\n");
    case("|xa\n  b\n", "x<lt><lt>j.", "a\n|b\n");
}
