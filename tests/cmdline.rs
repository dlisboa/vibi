//! Command-line history and completion.

use std::fs;
use std::path::PathBuf;

use vibi::testing::harness::Harness;

fn line(h: &Harness) -> String {
    h.app.editor.cmdline.text.clone()
}

#[test]
fn history_up_down() {
    let mut h = Harness::new("|a\nb\nc\n");
    h.keys(":2<CR>:3<CR>:<Up>");
    assert_eq!(line(&h), "3");
    h.keys("<Up>");
    assert_eq!(line(&h), "2");
    h.keys("<Down>");
    assert_eq!(line(&h), "3");
    h.keys("<Down>");
    assert_eq!(line(&h), "", "past the newest entry: the typed text");
}

#[test]
fn history_prefix_filter() {
    let mut h = Harness::new("|a\n");
    h.keys(":set nu<CR>:2<CR>:se<Up>");
    assert_eq!(
        line(&h),
        "set nu",
        "only entries that start with the typed text"
    );
}

#[test]
fn search_history_is_separate() {
    let mut h = Harness::new("|ab ab\n");
    h.keys("/b<CR>:1<CR>/<Up>");
    assert_eq!(line(&h), "b");
}

#[test]
fn tab_completes_command() {
    let mut h = Harness::new("|a\n");
    h.keys(":nohl<Tab>");
    assert_eq!(line(&h), "nohlsearch");
    let mut h = Harness::new("|a\n");
    h.keys(":vs<Tab>");
    assert_eq!(line(&h), "vsplit");
}

#[test]
fn tab_completes_readable_alias_and_cycles() {
    let mut h = Harness::new("|a\n");
    h.keys(":vert<Tab>");
    assert_eq!(line(&h), "vertical-split");
    let mut h = Harness::new("|a\n");
    h.keys(":wr<Tab>");
    let first = line(&h);
    h.keys("<Tab>");
    assert_ne!(line(&h), first, "Tab goes to the next match");
    h.keys("<S-Tab>");
    assert_eq!(line(&h), first);
    assert!(
        h.screen().contains("write"),
        "the matches are shown in the completion popup"
    );
}

#[test]
fn tab_completes_paths() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-tmp/cmdline/paths");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("subdir")).expect("create dir");
    fs::write(dir.join("notes.txt"), "x\n").expect("write");
    let mut h = Harness::new("|a\n");
    h.keys(&format!(":e {}/no<Tab>", dir.display()));
    assert_eq!(line(&h), format!("e {}/notes.txt", dir.display()));
    let mut h = Harness::new("|a\n");
    h.keys(&format!(":e {}/su<Tab>", dir.display()));
    assert_eq!(line(&h), format!("e {}/subdir/", dir.display()));
}

#[test]
fn tab_completes_options_and_buffers() {
    let mut h = Harness::new("|a\n");
    h.keys(":set scr<Tab>");
    assert_eq!(line(&h), "set scrolloff");
}

#[test]
fn tab_completes_filetypes() {
    let mut h = Harness::new("|a\n");
    h.keys(":filetype yam<Tab>");
    assert_eq!(line(&h), "filetype yaml");
    h.keys("<Esc>:ft det<Tab>");
    assert_eq!(line(&h), "ft detect");
}

#[test]
fn tab_completes_the_filetype_in_set() {
    let mut h = Harness::new("|a\n");
    h.keys(":set ft=yam<Tab>");
    assert_eq!(line(&h), "set ft=yaml");
    h.keys("<Esc>:set nu filetype=tom<Tab>");
    assert_eq!(line(&h), "set nu filetype=toml");
}
