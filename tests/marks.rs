//! The marks of a document through edits, undo and redo. A mark stays on
//! its line and at its text. The expected results are those of Vim, except
//! where a test says otherwise. The tracked lines of `:g` and the entries
//! of the jump list use the same rule.

use vibi::testing::harness::Harness;

const LINES: &str = "|ab\ncd\nef\ngh\n";
/// The second line is empty.
const GAP: &str = "|ab\n\nef\n";

/// Send `keys`, then type `Q` at the mark `a`.
#[track_caller]
fn at_mark(markup: &str, keys: &str, expected: &str) {
    let text = Harness::new(markup).keys(keys).keys("`aiQ<Esc>").text();
    assert_eq!(text, expected, "{markup:?} {keys}");
}

#[track_caller]
fn case(markup: &str, keys: &str, expected: &str) {
    assert_eq!(
        Harness::new(markup).keys(keys).text(),
        expected,
        "{markup:?} {keys}"
    );
}

#[test]
fn the_visual_marks_stay_on_lines_that_are_replaced() {
    case(LINES, "VjU:'<lt>,'>d<CR>", "ef\ngh\n");
    case(LINES, "jVjr-:'<lt>,'>d<CR>", "ab\ngh\n");
    case(LINES, "jVj<Esc>OX<Esc>:'<lt>,'>d<CR>", "ab\ngh\n");
}

#[test]
fn a_mark_in_replaced_text_keeps_its_place() {
    case(LINES, "jmbgUk'bx", "AB\nD\nef\ngh\n");
    at_mark(LINES, "jlmaVGU", "ab\nCQD\nEF\nGH\n");
}

#[test]
fn a_mark_after_replaced_text_stays_after_it() {
    at_mark(LINES, "jlmahrx", "ab\nxQd\nef\ngh\n");
    at_mark(LINES, "jlmak:%s/c/xyz/<CR>u", "ab\ncQd\nef\ngh\n");
}

/// In Vim, the mark stays in its column. Here it stays at its text.
#[test]
fn a_mark_stays_at_its_text_when_text_before_it_changes() {
    at_mark(LINES, "jlmak:%s/c/xyz/<CR>", "ab\nxyzQd\nef\ngh\n");
    at_mark(LINES, "jlma0iXY<Esc>", "ab\nXYcQd\nef\ngh\n");
}

#[test]
fn a_line_added_above_a_mark_moves_it_down() {
    case(LINES, "jmaOX<Esc>'ax", "ab\nX\nd\nef\ngh\n");
    at_mark(LINES, "jmakyyp", "ab\nab\nQcd\nef\ngh\n");
    at_mark(LINES, "jmayyP", "ab\ncd\nQcd\nef\ngh\n");
    at_mark(GAP, "jmaOx<Esc>", "ab\nx\nQ\nef\n");
    at_mark(GAP, "yyjmaP", "ab\nab\nQ\nef\n");
}

#[test]
fn a_line_added_below_a_mark_does_not_move_it() {
    at_mark(LINES, "jmaox<Esc>", "ab\nQcd\nx\nef\ngh\n");
    at_mark(GAP, "jmaox<Esc>", "ab\nQ\nx\nef\n");
    at_mark(GAP, "yyjmap", "ab\nQ\nab\nef\n");
    at_mark(GAP, "jma:t.<CR>", "ab\nQ\n\nef\n");
    at_mark(GAP, "jma:r !echo hi<CR>", "ab\nQ\nhi\nef\n");
    // The last line can have no line break, and the text can be empty.
    at_mark("a|b", "maox<Esc>", "aQb\nx\n");
    at_mark("|", "maox<Esc>", "Q\nx\n");
}

#[test]
fn text_typed_at_a_mark_goes_after_it() {
    at_mark(LINES, "jmaiXY<Esc>", "ab\nQXYcd\nef\ngh\n");
    at_mark(LINES, "jlmai<CR><Esc>", "ab\nQc\nd\nef\ngh\n");
}

/// In Vim, the mark stays on the empty line. Here it goes with its text.
#[test]
fn a_line_break_at_the_start_of_the_line_moves_the_mark() {
    at_mark(LINES, "jmai<CR><Esc>", "ab\n\nQcd\nef\ngh\n");
}

#[test]
fn undo_and_redo_give_a_mark_its_place_back() {
    at_mark(LINES, "jmaddu", "ab\nQcd\nef\ngh\n");
    at_mark(LINES, "jlmaddu", "ab\ncQd\nef\ngh\n");
    at_mark(LINES, "jmaggddu", "ab\nQcd\nef\ngh\n");
    at_mark(LINES, "jjmaggVjdu", "ab\ncd\nQef\ngh\n");
    at_mark(LINES, "jmaggddu<C-r>", "Qcd\nef\ngh\n");
    at_mark(LINES, "jlmaVGUu", "ab\ncQd\nef\ngh\n");
}

#[test]
fn undo_does_not_move_a_mark_that_was_set_again() {
    at_mark(LINES, "jlmaggddGmau", "ab\ncd\nef\nQgh\n");
}

#[test]
fn a_mark_moves_with_its_line() {
    at_mark(LINES, "jma:m0<CR>", "Qcd\nab\nef\ngh\n");
    at_mark(LINES, "jlma:m$<CR>", "ab\nef\ngh\ncQd\n");
    at_mark(LINES, "jlma:m$<CR>u", "ab\ncQd\nef\ngh\n");
    at_mark(LINES, "jlma:m$<CR>u<C-r>", "ab\nef\ngh\ncQd\n");
    at_mark("|ab\ncd\nef", "jlma:m$<CR>", "ab\nef\ncQd");
    at_mark("|ab\ncd\nef", "Gma:m0<CR>", "Qef\nab\ncd");
    // The lines between move the other way.
    at_mark(LINES, "jma:1m2<CR>", "Qcd\nab\nef\ngh\n");
    at_mark(LINES, "jma:3m0<CR>", "ef\nab\nQcd\ngh\n");
    at_mark(GAP, "jma:3m0<CR>", "ef\nab\nQ\n");
    case(LINES, "jVj<Esc>:'<lt>,'>m0<CR>:'<lt>,'>d<CR>", "ab\ngh\n");
    case(LINES, "jVj<Esc>:'<lt>,'>m0<CR>gvd", "ab\ngh\n");
}

#[test]
fn a_filter_keeps_the_line_number_of_a_mark() {
    case(LINES, "Vj<Esc>:%!sort -r<CR>:'<lt>,'>d<CR>", "cd\nab\n");
    at_mark("|ccc\nb\naa\n", "jma:%!sort<CR>", "aa\nQb\nccc\n");
    at_mark(
        LINES,
        "jma:%!sed p<CR>",
        "ab\nQab\ncd\ncd\nef\nef\ngh\ngh\n",
    );
    at_mark("|ccc\nb\naa\ndd\n", "Gma:1,3!sort<CR>", "aa\nb\nccc\nQdd\n");
    // More output, less output and none.
    let long = "ab\nab\ncd\ncd\nef\nef\nQgh\n";
    at_mark(LINES, "Gma:1,3!sed p<CR>", long);
    at_mark(LINES, "Gma:1,3!head -1<CR>", "ab\nQgh\n");
    at_mark(LINES, "Gma:1,3!true<CR>", "Qgh\n");
    at_mark("|ab\ncd", "Gma:%!cat<CR>", "ab\nQcd");
}

#[test]
fn global_runs_on_each_line_that_it_marked() {
    let pasted = "ab\nab\ncd\nab\nef\nab\ngh\nab\n";
    case(LINES, "yy:g/./normal p<CR>", pasted);
    case(LINES, ":g/./normal gUj<CR>", "AB\nCD\nEF\nGH\n");
    case(LINES, ":g/./m0<CR>", "gh\nef\ncd\nab\n");
    case(LINES, ":g/[ae]/m$<CR>", "cd\ngh\nab\nef\n");
    case(LINES, ":g/./t.<CR>", "ab\nab\ncd\ncd\nef\nef\ngh\ngh\n");
}

#[test]
fn a_jump_list_entry_stays_on_its_line() {
    case(
        LINES,
        "jGkkOX<Esc>gg<C-o><C-o><C-o>iQ<Esc>",
        "ab\nX\nQcd\nef\ngh\n",
    );
    case(
        LINES,
        "jlGggVGUG<C-o><C-o><C-o>iQ<Esc>",
        "AB\nCQD\nEF\nGH\n",
    );
}

#[test]
fn the_cursor_of_another_window_stays_at_its_text() {
    case(LINES, "jl<C-w>s<C-w>kVGU<C-w>jiQ<Esc>", "ab\nCQD\nEF\nGH\n");
    case(
        LINES,
        "jl<C-w>s<C-w>k:m$<CR><C-w>jiQ<Esc>",
        "ab\nef\ngh\ncQd\n",
    );
}

#[test]
fn a_reload_keeps_the_marks() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-tmp/marks-reload");
    std::fs::create_dir_all(&dir).expect("create dir");
    let file = dir.join("f.txt");
    std::fs::write(&file, "one\ntwo\nthree\n").expect("write file");
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>jlmagg:e!<CR>`a", file.display()));
    assert_eq!(h.markup(), "one\nt|wo\nthree\n");
    // A mark below the end of the new text goes to its last line.
    h.keys("Gmbgg");
    std::fs::write(&file, "uno\n").expect("write file");
    h.keys(":e!<CR>`b");
    assert_eq!(h.markup(), "|uno\n");
}
