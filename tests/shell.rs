//! Shell commands and filters. The harness uses a `TestBackend`, so `:!`
//! captures the output into the message line.

use std::fs;
use std::path::PathBuf;

use vibi::testing::harness::Harness;

fn tmp(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp/shell")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    dir
}

#[test]
fn bang_echo_message() {
    let mut h = Harness::new("|a\n");
    h.keys(":!echo hi<CR>");
    assert_eq!(h.message().as_deref(), Some("hi"));
    assert_eq!(h.text(), "a\n");
}

#[test]
fn read_bang_inserts_below() {
    let mut h = Harness::new("|a\nb\n");
    h.keys(":r !printf 'x\\ny\\n'<CR>");
    assert_eq!(h.markup(), "a\n|x\ny\nb\n");
}

#[test]
fn read_file_inserts_below() {
    let dir = tmp("read_file");
    let path = dir.join("in.txt");
    fs::write(&path, "one\ntwo\n").expect("write");
    let mut h = Harness::new("|a\n");
    h.keys(&format!(":r {}<CR>", path.display()));
    assert_eq!(h.text(), "a\none\ntwo\n");
}

#[test]
fn filter_sort() {
    let mut h = Harness::new("|c\na\nb\n");
    h.keys(":%!sort<CR>");
    assert_eq!(h.text(), "a\nb\nc\n");
}

#[test]
fn filter_range_and_undo() {
    let mut h = Harness::new("|z\ny\nx\nw\n");
    h.keys(":2,3!sort<CR>");
    assert_eq!(h.text(), "z\nx\ny\nw\n");
    h.keys("u");
    assert_eq!(h.text(), "z\ny\nx\nw\n");
}

#[test]
fn filter_output_without_a_line_break_stays_on_its_line() {
    let mut h = Harness::new("|a\nb\nc\n");
    h.keys(":1,2!printf x<CR>");
    assert_eq!(h.text(), "x\nc\n");
}

#[test]
fn filter_failure_keeps_buffer() {
    let mut h = Harness::new("|a\nb\n");
    h.keys(":%!echo oops >&2; exit 3<CR>");
    assert_eq!(h.text(), "a\nb\n");
    assert!(
        h.message().is_some_and(|m| m.contains("oops")),
        "{:?}",
        h.message()
    );
}

#[test]
fn bang_operator() {
    let mut h = Harness::new("|b\na\nc\n");
    h.keys("!j");
    assert_eq!(h.app.editor.cmdline.text, "1,2!");
    h.keys("sort<CR>");
    assert_eq!(h.text(), "a\nb\nc\n");
    let mut h = Harness::new("|abc\nd\n");
    h.keys("!!tr a-z A-Z<CR>");
    assert_eq!(h.text(), "ABC\nd\n");
}

#[test]
fn percent_expands_filename_quoted() {
    let dir = tmp("percent");
    let path = dir.join("my file.txt");
    fs::write(&path, "x\n").expect("write");
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>", path.display()));
    h.keys(":!cat %<CR>");
    assert_eq!(h.message().as_deref(), Some("x"));
}

#[test]
fn suspend_ex_names_and_aliases() {
    use vibi::commands::ex::find;

    for name in ["suspend", "sus", "susp", "suspe", "suspen", "stop"] {
        assert_eq!(find(name).map(|c| c.name), Some("suspend"), "{name}");
    }
    assert_eq!(find("s").map(|c| c.name), Some("substitute"));
    assert_eq!(find("su").map(|c| c.name), Some("substitute"));
}

#[test]
fn suspend_headless_is_a_noop_with_message() {
    use vibi::editor::message::Level;
    use vibi::editor::mode::{Mode, VisualKind};

    let expected = "Suspend requires an interactive terminal";
    for keys in ["<C-z>", ":suspend<CR>", ":stop<CR>", ":sus<CR>"] {
        let mut h = Harness::new("|hello\n");
        h.keys(keys);
        assert_eq!(h.text(), "hello\n", "{keys}");
        assert_eq!(h.mode(), Mode::Normal, "{keys}");
        assert_eq!(h.message().as_deref(), Some(expected), "{keys}");
        assert_eq!(
            h.app.editor.message.as_ref().map(|m| m.level),
            Some(Level::Info),
            "{keys}"
        );
    }

    let mut h = Harness::new("|hello world\n");
    h.keys("vw<C-z>");
    assert_eq!(h.mode(), Mode::Visual(VisualKind::Char));
    assert_eq!(h.message().as_deref(), Some(expected));
    assert_eq!(h.text(), "hello world\n");
}
