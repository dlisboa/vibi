//! The recent files: the picker (`<Space>o`, `:recent`) and the saved list.

use std::fs;
use std::path::PathBuf;

use vibi::testing::harness::Harness;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// The screen row that shows `text` first.
fn row_of(h: &Harness, text: &str) -> usize {
    h.screen()
        .lines()
        .position(|l| l.contains(text))
        .unwrap_or_else(|| panic!("{text:?} is not on the screen:\n{}", h.screen()))
}

#[test]
fn space_o_lists_the_recent_files_most_recent_first() {
    let mut h = Harness::with_size("|a\n", 80, 18);
    h.app.editor.recent_files = vec![fixture("hello.txt"), fixture("sample.rs")];
    h.keys("<Space>o");
    assert!(h.app.layers.has("picker"), "recent picker opens");
    assert!(
        row_of(&h, "fixtures/hello.txt") < row_of(&h, "fixtures/sample.rs"),
        "most recent first:\n{}",
        h.screen()
    );
}

#[test]
fn recent_picker_filters_and_enter_opens_the_file() {
    let mut h = Harness::with_size("|a\n", 80, 18);
    h.app.editor.recent_files = vec![fixture("hello.txt"), fixture("sample.rs")];
    h.keys(":recent<CR>");
    assert!(h.app.layers.has("picker"), ":recent opens the picker");
    h.keys("sampl<CR>");
    assert!(!h.app.layers.has("picker"));
    assert_eq!(h.app.editor.current().1.display_name(), "sample.rs");
}

#[test]
fn recent_picker_skips_files_that_are_gone() {
    let mut h = Harness::with_size("|a\n", 80, 18);
    h.app.editor.recent_files = vec![fixture("no-such-file.txt"), fixture("hello.txt")];
    h.keys("<Space>o");
    assert!(h.screen().contains("fixtures/hello.txt"));
    assert!(!h.screen().contains("no-such-file"));
}

#[test]
fn recent_picker_without_files_shows_a_message() {
    let mut h = Harness::with_size("|a\n", 80, 18);
    h.app.editor.recent_files.clear();
    h.keys("<Space>o");
    assert!(!h.app.layers.has("picker"));
    assert_eq!(h.message().as_deref(), Some("No recent files found"));
}

#[test]
fn opening_a_file_puts_it_first_in_the_recent_list() {
    let mut h = Harness::with_size("|a\n", 80, 18);
    let (hello, sample) = (fixture("hello.txt"), fixture("sample.rs"));
    h.app.editor.recent_files = vec![hello.clone(), sample.clone()];
    h.app.editor.open_path(&sample).expect("opens");
    assert_eq!(h.app.editor.recent_files, vec![sample, hello]);
}

#[test]
fn the_list_is_saved_only_in_the_store_of_the_editor() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-tmp/recent_store");
    let _ = fs::remove_dir_all(&dir);
    let store = dir.join("vibi/recent");
    let (hello, sample) = (fixture("hello.txt"), fixture("sample.rs"));

    let mut h = Harness::with_size("|a\n", 80, 18);
    assert_eq!(h.app.editor.recent_store, None, "tests save nothing");
    h.app.editor.use_recent_store(Some(store.clone()));
    h.app.editor.open_path(&hello).expect("opens");
    h.app.editor.open_path(&sample).expect("opens");
    let saved = format!("{}\n{}\n", sample.display(), hello.display());
    assert_eq!(fs::read_to_string(&store).expect("read"), saved);

    let mut next = Harness::with_size("|a\n", 80, 18);
    next.app.editor.use_recent_store(Some(store));
    assert_eq!(next.app.editor.recent_files, vec![sample, hello]);
}
