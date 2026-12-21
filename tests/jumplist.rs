//! The jump list: `<C-o>` and `<C-i>` after each kind of jump. A jump can
//! stay in the buffer (`G`, `/`), go to another buffer (`:e`, `:b`, a
//! picker) or go to a help page (`:help`, `<C-]>`).

use std::fs;
use std::path::{Path, PathBuf};

use vibi::app::file_list::{FileItem, FileLister};
use vibi::job;
use vibi::testing::harness::Harness;

/// Files `a.txt`, `b.txt` and `c.txt` in a new directory. Each file has
/// four lines: `{name}1` to `{name}4`.
fn files(test: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp/jumplist")
        .join(test);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let paths = ["a", "b", "c"].map(|n| {
        let path = dir.join(format!("{n}.txt"));
        fs::write(&path, format!("{n}1\n{n}2\n{n}3\n{n}4\n")).expect("write");
        path
    });
    let [a, b, c] = paths;
    (a, b, c)
}

fn name(h: &Harness) -> String {
    h.app.editor.current().1.display_name()
}

/// The 0-based line of the primary cursor.
fn line(h: &Harness) -> usize {
    let (view, doc) = h.app.editor.current();
    doc.text.char_to_line(view.cursors.primary().pos)
}

fn edit(h: &mut Harness, path: &Path) {
    h.keys(&format!(":e {}<CR>", path.display()));
}

#[test]
fn ctrl_o_returns_from_a_file_that_e_opened() {
    let (a, b, _) = files("edit");
    let mut h = Harness::new("");
    edit(&mut h, &a);
    h.keys("3G");
    edit(&mut h, &b);
    h.keys("<C-o>");
    assert_eq!(name(&h), "a.txt");
    assert_eq!(line(&h), 2, "the old line in the old file");
    h.keys("<C-i>");
    assert_eq!(name(&h), "b.txt");
}

#[test]
fn ctrl_o_returns_across_buffer_commands() {
    let (a, b, c) = files("buffers");
    let mut h = Harness::new("");
    edit(&mut h, &a);
    edit(&mut h, &b);
    edit(&mut h, &c);
    for keys in [
        ":b a.txt<CR>",
        ":bn<CR>",
        ":bp<CR>",
        "<C-^>",
        ":e#<CR>",
        ":enew<CR>",
    ] {
        let from = name(&h);
        h.keys(keys);
        assert_ne!(name(&h), from, "{keys} switches the buffer");
        h.keys("<C-o>");
        assert_eq!(name(&h), from, "<C-o> after {keys}");
        h.keys("<C-i>");
        assert_ne!(name(&h), from, "<C-i> after {keys}");
        h.keys("<C-o>");
    }
}

#[test]
fn ctrl_o_and_ctrl_i_walk_several_files() {
    let (a, b, c) = files("walk");
    let mut h = Harness::new("");
    edit(&mut h, &a);
    h.keys("j");
    edit(&mut h, &b);
    h.keys("2j");
    edit(&mut h, &c);
    h.keys("<C-o>");
    assert_eq!((name(&h), line(&h)), ("b.txt".into(), 2));
    h.keys("<C-o>");
    assert_eq!((name(&h), line(&h)), ("a.txt".into(), 1));
    h.keys("<C-i><C-i>");
    assert_eq!(name(&h), "c.txt");
}

#[test]
fn e_on_the_current_file_is_not_a_jump() {
    let (a, b, _) = files("same");
    let mut h = Harness::new("");
    edit(&mut h, &a);
    edit(&mut h, &b);
    edit(&mut h, &b);
    h.keys("<C-o>");
    assert_eq!(name(&h), "a.txt");
}

#[test]
fn ctrl_o_skips_a_deleted_buffer() {
    let (a, b, _) = files("deleted");
    let mut h = Harness::new("|x\n");
    edit(&mut h, &a);
    edit(&mut h, &b);
    h.keys(":bd a.txt<CR>");
    h.keys("<C-o>");
    assert_eq!(h.text(), "x\n", "a.txt is gone, so <C-o> goes on to x");
}

#[test]
fn ctrl_o_returns_from_the_buffer_picker() {
    let (a, b, _) = files("buffer_picker");
    let mut h = Harness::new("");
    edit(&mut h, &a);
    h.keys("4G");
    edit(&mut h, &b);
    h.keys("<C-o>");
    h.keys("<Space>b");
    assert!(h.app.layers.has("picker"));
    h.keys("b.txt<CR>");
    assert_eq!(name(&h), "b.txt");
    h.keys("<C-o>");
    assert_eq!((name(&h), line(&h)), ("a.txt".into(), 3));
}

#[test]
fn ctrl_o_returns_from_the_recent_files_picker() {
    let (a, b, _) = files("recent_picker");
    let mut h = Harness::with_size("", 80, 18);
    edit(&mut h, &a);
    h.keys("2G");
    h.app.editor.recent_files = vec![b];
    h.keys("<Space>o");
    assert!(h.app.layers.has("picker"));
    h.keys("<CR>");
    assert_eq!(name(&h), "b.txt");
    h.keys("<C-o>");
    assert_eq!((name(&h), line(&h)), ("a.txt".into(), 1));
    h.keys("<C-i>");
    assert_eq!(name(&h), "b.txt");
}

#[test]
fn ctrl_o_returns_from_the_file_picker() {
    let (a, b, _) = files("file_picker");
    let dir = b.parent().expect("dir").to_path_buf();
    let mut h = Harness::with_size("", 80, 18);
    edit(&mut h, &a);
    h.keys("3G");
    h.app.file_lister = FileLister::new(move |_root: &Path, sink: &job::Sink<FileItem>| {
        sink.add(FileItem::new(&dir, Path::new("b.txt")));
    });
    h.keys("<Space>f");
    h.wait_until(|h| h.screen().contains("1/1"));
    h.keys("<CR>");
    assert_eq!(name(&h), "b.txt");
    h.keys("<C-o>");
    assert_eq!((name(&h), line(&h)), ("a.txt".into(), 2));
}

#[cfg(feature = "lang-rust")]
#[test]
fn ctrl_o_returns_from_the_symbol_picker() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.rs");
    let mut h = Harness::with_size("", 80, 18);
    edit(&mut h, &path);
    h.keys("<Space>s");
    assert!(h.app.layers.has("picker"));
    h.keys("main<CR>");
    assert_eq!(line(&h), 13, "fn main");
    h.keys("<C-o>");
    assert_eq!(line(&h), 0);
}

/// The index of the help, with the cursor on the `|motions|` link.
fn help_index_on_motions_link(h: &mut Harness) -> usize {
    h.keys(":help<CR>");
    let text = h.text();
    let line = text
        .lines()
        .position(|l| l.contains("|motions|"))
        .expect("the index links |motions|");
    let col = text
        .lines()
        .nth(line)
        .expect("line")
        .find("|motions|")
        .expect("link")
        + 2;
    // `j`, not `G`: `G` is a jump too.
    h.keys(&format!("{line}j0{col}l"));
    line
}

#[test]
fn ctrl_o_returns_from_a_help_tag() {
    let mut h = Harness::new("hello");
    let link_line = help_index_on_motions_link(&mut h);
    h.keys("<C-]>");
    assert!(h.text().starts_with("# Motions"), "{}", h.text());
    h.keys("j");
    h.keys("<C-o>");
    assert!(h.text().starts_with("# vibi help"), "{}", h.text());
    assert_eq!(line(&h), link_line, "the cursor is on the link again");
    h.keys("<C-i>");
    assert!(h.text().starts_with("# Motions"), "{}", h.text());
    assert_eq!(h.app.editor.views.len(), 2, "one help window");
}

#[test]
fn ctrl_o_walks_back_through_help_pages_to_the_file() {
    let mut h = Harness::new("hello");
    help_index_on_motions_link(&mut h);
    h.keys("<C-]>");
    h.keys(":help dd<CR>");
    h.keys("<C-o>");
    assert!(h.text().starts_with("# Motions"), "{}", h.text());
    h.keys("<C-o>");
    assert!(h.text().starts_with("# vibi help"), "{}", h.text());
    h.keys("<C-o>");
    assert_eq!(h.text(), "hello", "back to the file window");
    assert_eq!(h.app.editor.views.len(), 2, "the help window stays");
    h.keys("<C-i>");
    assert!(h.text().starts_with("# vibi help"), "{}", h.text());
}

#[test]
fn two_jumps_from_the_same_line_make_one_entry() {
    let mut h = Harness::new("|x x x\ny");
    h.keys("/x<CR>n");
    assert_eq!(h.markup(), "x x |x\ny");
    h.keys("<C-o>");
    assert_eq!(
        h.markup(),
        "x x |x\ny",
        "all entries are on line 1: one entry"
    );
    h.keys("j<C-o>");
    assert_eq!(h.markup(), "x x |x\ny");
}

#[test]
fn a_new_jump_after_ctrl_o_keeps_the_newer_entries() {
    let mut h = Harness::new("|a\nb\nc\nd");
    h.keys("G<C-o>");
    assert_eq!(h.markup(), "|a\nb\nc\nd");
    h.keys("2G");
    h.keys("<C-o>");
    assert_eq!(h.markup(), "|a\nb\nc\nd");
    h.keys("<C-o>");
    assert_eq!(h.markup(), "a\nb\nc\n|d", "as in vim, d stays in the list");
}

#[test]
fn entries_follow_their_text_through_edits() {
    let mut h = Harness::new("a\nb\n|c");
    h.keys("gg");
    h.keys("Onew<Esc>");
    h.keys("<C-o>");
    assert_eq!(h.markup(), "new\na\nb\n|c");
}

#[test]
fn each_jump_in_the_buffer_goes_into_the_list() {
    for keys in ["G", "/foo<CR>", "*", "%", ":4<CR>", "jmmk'm", "jmmk`m"] {
        let mut h = Harness::new("|x(\nfoo x\n)\nlast\nx");
        h.keys(keys);
        let after = h.markup();
        assert_ne!(after, "|x(\nfoo x\n)\nlast\nx", "{keys} moves");
        h.keys("<C-o>");
        assert_eq!(h.markup(), "|x(\nfoo x\n)\nlast\nx", "<C-o> after {keys}");
        h.keys("<C-i>");
        assert_eq!(h.markup(), after, "<C-i> after {keys}");
    }
}

#[test]
fn an_entry_after_an_edit_in_the_same_macro_is_not_mapped_twice() {
    let mut h = Harness::new("|a\nb\nc\nd\ne");
    h.keys("qqOx<Esc>jjGq");
    h.keys("u");
    h.keys("gg");
    h.keys("@q");
    h.keys("<C-o>");
    assert_eq!(h.markup(), "x\na\n|b\nc\nd\ne");
}
