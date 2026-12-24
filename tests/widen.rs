//! Widen and narrow the selection (`<C-9>`, `<C-0>`), and the `<Space>`
//! leader.

use vibi::editor::mode::{Mode, VisualKind};
use vibi::testing::harness::Harness;

#[track_caller]
fn text_after(before: &str, keys: &str) -> String {
    let mut h = Harness::new(before);
    h.keys(keys);
    h.text()
}

#[test]
fn alt_o_word_then_quotes_then_parens() {
    let mut h = Harness::new("f(\"a|bc d\")");
    h.keys("<C-9>");
    assert_eq!(h.app.editor.mode, Mode::Visual(VisualKind::Char));
    assert_eq!(text_after("f(\"a|bc d\")", "<C-9>d"), "f(\" d\")");
    assert_eq!(text_after("f(\"a|bc d\")", "<C-9><C-9>d"), "f(\"d\")");
    assert_eq!(text_after("f(\"a|bc d\")", "<C-9><C-9><C-9>d"), "f(\"\")");
    assert_eq!(text_after("f(\"a|bc d\")", "<C-9><C-9><C-9><C-9>d"), "f()");
    assert_eq!(
        text_after("f(\"a|bc d\")", "<C-9><C-9><C-9><C-9><C-9>d"),
        "f"
    );
}

#[test]
fn alt_o_multiline_block_then_paragraph() {
    // `aw` does not take the indent, so it is the same text as `iw` here, and
    // the ladder skips it.
    let before = "fn x() {\n    a|b\n}\n\nnext\n";
    assert_eq!(text_after(before, "<C-9>d"), "fn x() {\n    \n}\n\nnext\n");
    assert_eq!(text_after(before, "<C-9><C-9>d"), "fn x() {\n}\n\nnext\n");
    assert_eq!(text_after(before, "<C-9><C-9><C-9>d"), "fn x() \n\nnext\n");
    assert_eq!(text_after(before, "<C-9><C-9><C-9><C-9>d"), "\nnext\n");
}

#[test]
fn alt_o_ends_at_whole_file() {
    let mut h = Harness::new("a|b\n\ncd\n");
    h.keys("<C-9><C-9><C-9><C-9><C-9><C-9>");
    assert_eq!(h.mode(), Mode::Visual(VisualKind::Line));
    h.keys("d");
    assert_eq!(h.text(), "");
}

#[test]
fn alt_o_takes_the_last_line_break_of_the_text() {
    assert_eq!(text_after("a\n\nb |c\n", "<C-9><C-9><C-9>d"), "a\n\n");
    let mut h = Harness::new("a\n\nb |c\n");
    h.keys("<C-9><C-9><C-9><C-0>");
    assert_eq!(h.mode(), Mode::Visual(VisualKind::Char), "back to `aw`");
}

#[test]
fn alt_i_steps_back() {
    assert_eq!(
        text_after("f(\"a|bc d\")", "<C-9><C-9><C-9><C-0><C-0>d"),
        "f(\" d\")"
    );
    let mut h = Harness::new("f(a|b)");
    h.keys("<C-9><C-0>");
    assert_eq!(h.app.editor.mode, Mode::Normal);
    assert_eq!(h.markup(), "f(a|b)");
}

#[test]
fn alt_o_multicursor_each_own_stack() {
    assert_eq!(text_after("(|a) [b|b]", "<C-9><C-9>d"), " ");
    assert_eq!(text_after("(|a) [b|b]", "<C-9><C-9><C-0>d"), "() []");
}

#[test]
fn alt_o_then_d() {
    assert_eq!(text_after("x [o|ne two] y", "<C-9><C-9><C-9>d"), "x [] y");
}

#[test]
fn space_leader() {
    let mut h = Harness::new("|a\nb");
    h.keys("<Space>wv");
    assert_eq!(h.app.editor.views.len(), 2);
    h.keys("<Space>f");
    assert!(h.app.layers.has("picker"));
    h.keys("<Esc>");
    h.keys("/a<CR><C-l>");
    assert!(!h.app.editor.hlsearch);
}

#[test]
fn clear_command_is_nohlsearch() {
    let mut h = Harness::new("|a a\n");
    h.keys("/a<CR>");
    assert!(h.app.editor.hlsearch);
    h.keys(":clear<CR>");
    assert!(!h.app.editor.hlsearch);
}

#[test]
fn filetype_change_resets_widen() {
    let mut h = Harness::new("a: [|1, 2]\n");
    h.keys("<C-9>");
    assert_eq!(h.app.editor.current().0.widen.stacks.len(), 1);
    h.keys(":filetype yaml<CR>");
    assert_eq!(
        h.app.editor.current().0.widen.stacks,
        Vec::<Vec<(usize, usize)>>::new(),
        "a new language drops the ranges of the old ladder"
    );
    h.keys("<C-9><C-9>");
    let range = h.app.editor.current().0.cursors.primary().range();
    assert_eq!(range, (3, 9), "the YAML ladder: the flow sequence");
}

/// A harness whose view has one widen stack.
fn with_widen(text: &str) -> Harness {
    let mut h = Harness::new(text);
    h.app.editor.current_mut().0.widen.stacks = vec![vec![(0, 1)]];
    h
}

#[test]
fn first_save_with_new_language_resets_widen() {
    let dir = std::env::temp_dir().join(format!("vibi-widen-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the test directory");
    let mut h = with_widen("|{}\n");
    h.keys(&format!(":w! {}<CR>", dir.join("x.json").display()));
    assert_eq!(h.app.editor.current().1.language(), Some("json"));
    assert_eq!(h.app.editor.current().0.widen.stacks.len(), 0);
}

#[test]
fn reload_with_new_language_resets_widen() {
    let dir = std::env::temp_dir().join(format!("vibi-widen-e-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the test directory");
    let path = dir.join("x.json");
    std::fs::write(&path, "{}\n").expect("write x.json");
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>:filetype yaml<CR>", path.display()));
    h.app.editor.current_mut().0.widen.stacks = vec![vec![(0, 1)]];
    h.keys(":e<CR>");
    assert_eq!(h.app.editor.current().1.language(), Some("json"));
    assert_eq!(h.app.editor.current().0.widen.stacks.len(), 0);
}
