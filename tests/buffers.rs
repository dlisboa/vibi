//! Buffers (:ls :b :bn :bp :bd, alternate file) and :set.

use std::fs;
use std::path::PathBuf;

use vibi::testing::harness::Harness;

/// Two files a.txt and b.txt in a new directory.
fn two_files(name: &str) -> (PathBuf, PathBuf) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp/buffers")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
    fs::write(&a, "aaa\n").expect("write");
    fs::write(&b, "bbb\n").expect("write");
    (a, b)
}

fn open_both(name: &str) -> Harness {
    let (a, b) = two_files(name);
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>:e {}<CR>", a.display(), b.display()));
    h
}

#[test]
fn ls_lists_buffers() {
    let mut h = open_both("ls");
    h.keys(":ls<CR>");
    let message = h.message().unwrap_or_default();
    let lines: Vec<&str> = message.lines().collect();
    assert_eq!(lines.len(), 3, "{message}");
    assert!(
        lines[1].contains('#') && lines[1].contains("\"a.txt\""),
        "{message}"
    );
    assert!(
        lines[2].contains("%a") && lines[2].contains("\"b.txt\"") && lines[2].contains("line 1"),
        "{message}"
    );
    assert!(
        h.screen().contains("\"a.txt\""),
        "the list is drawn over the bottom rows"
    );
    h.keys("j");
    assert_eq!(h.message(), None, "the next key closes the list");
}

#[test]
fn bn_bp_and_b() {
    let mut h = open_both("cycle");
    h.keys(":bp<CR>");
    assert_eq!(h.text(), "aaa\n");
    h.keys(":bn<CR>");
    assert_eq!(h.text(), "bbb\n");
    h.keys(":bnext<CR>");
    assert_eq!(h.text(), "", "the first, empty buffer");
    h.keys(":b 2<CR>");
    assert_eq!(h.text(), "aaa\n");
    h.keys(":b b.t<CR>");
    assert_eq!(h.text(), "bbb\n");
    h.keys(":b nope<CR>");
    assert!(h.message().is_some_and(|m| m.starts_with("E94")));
}

#[test]
fn bd_modified_refuses() {
    let mut h = open_both("bd");
    h.keys("x:bd<CR>");
    assert!(
        h.message().is_some_and(|m| m.starts_with("E89")),
        "{:?}",
        h.message()
    );
    h.keys(":bd!<CR>");
    assert_eq!(h.text(), "aaa\n", "the window shows the alternate buffer");
    h.keys(":ls<CR>");
    assert!(!h.message().unwrap_or_default().contains("b.txt"));
}

#[test]
fn alternate_file() {
    let mut h = open_both("alt");
    h.keys(":e#<CR>");
    assert_eq!(h.text(), "aaa\n");
    h.keys("<C-^>");
    assert_eq!(h.text(), "bbb\n");
}

#[test]
fn write_all() {
    let (a, b) = two_files("wa");
    let mut h = Harness::new("");
    h.keys(&format!(
        ":e {}<CR>x:e {}<CR>x:wa<CR>",
        a.display(),
        b.display()
    ));
    assert_eq!(fs::read_to_string(&a).expect("read"), "aa\n");
    assert_eq!(fs::read_to_string(&b).expect("read"), "bb\n");
    h.keys(":xa<CR>");
    assert!(h.app.editor.should_quit);
}

#[test]
fn set_bool_and_number() {
    let mut h = Harness::with_size("|a\n", 20, 4);
    h.keys(":set nonu<CR>");
    assert!(!h.app.editor.config.options.number);
    assert!(h.screen().starts_with('a'));
    h.keys(":set nu! ts=2 et<CR>");
    assert!(h.app.editor.config.options.number);
    assert_eq!(h.app.editor.tab_width(), 2);
    h.keys(":set invnu<CR>");
    assert!(!h.app.editor.config.options.number);
    h.keys(":se rnu so=3<CR>");
    assert!(h.app.editor.config.options.relative_number);
    assert_eq!(h.app.editor.config.options.scrolloff, 3);
}

#[test]
fn set_query_and_errors() {
    let mut h = Harness::new("|a\n");
    h.keys(":set ts?<CR>");
    assert_eq!(h.message().as_deref(), Some("tabstop=4"));
    h.keys(":set nu?<CR>");
    assert_eq!(h.message().as_deref(), Some("number"));
    h.keys(":set nonu<CR>:set number?<CR>");
    assert_eq!(h.message().as_deref(), Some("nonumber"));
    h.keys(":set bogus<CR>");
    assert_eq!(h.message().as_deref(), Some("E518: Unknown option: bogus"));
    h.keys(":set ts=x<CR>");
    assert!(h.message().is_some_and(|m| m.starts_with("E521")));
}

#[test]
fn cd_and_pwd() {
    let mut h = Harness::new("|a\n");
    h.keys(":pwd<CR>");
    let cwd = std::env::current_dir().expect("cwd");
    assert_eq!(h.message(), Some(cwd.display().to_string()));
}

#[test]
fn filepath_shows_the_absolute_path_of_the_file() {
    let (a, _) = two_files("filepath");
    let cwd = std::env::current_dir().expect("cwd");
    let relative = a
        .strip_prefix(&cwd)
        .expect("the test files are under the cwd");
    let dir = relative.parent().expect("parent");
    let name = dir.file_name().expect("dir name").to_string_lossy();
    let typed = dir.join("..").join(&*name).join("./a.txt");
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>", typed.display()));
    h.keys(":filepath<CR>");
    assert_eq!(h.message(), Some(a.display().to_string()));
    h.keys(":path<CR>");
    assert_eq!(h.message(), Some(a.display().to_string()), "the alias");
}

#[test]
fn filepath_without_a_file_is_an_error() {
    let mut h = Harness::new("|a\n");
    h.keys(":filepath<CR>");
    assert_eq!(h.message().as_deref(), Some("E32: No file name"));
}

#[test]
fn enew_without_a_name_shows_an_empty_unnamed_buffer() {
    let (a, _) = two_files("enew_plain");
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>:enew<CR>", a.display()));
    assert_eq!(h.text(), "");
    h.keys(":ls<CR>");
    assert!(h.screen().contains("a.txt"), "old buffer stays loaded");
}

#[test]
fn enew_with_a_name_creates_the_file_on_write() {
    let (a, _) = two_files("enew_named");
    let new = a.with_file_name("fresh.txt");
    let mut h = Harness::new("");
    h.keys(&format!(":enew {}<CR>ihello<Esc>:w<CR>", new.display()));
    assert_eq!(fs::read_to_string(&new).expect("file"), "hello\n");
}

#[test]
fn enew_refuses_an_existing_file() {
    let (a, _) = two_files("enew_exists");
    let mut h = Harness::new("keep");
    h.keys(&format!(":enew {}<CR>", a.display()));
    assert!(h.screen().contains("E13"));
    assert_eq!(h.text(), "keep");
}

/// `gd` into another file: `<C-o>` must return to the old file and place,
/// not to the same char index in the new file.
#[test]
fn ctrl_o_after_a_jump_to_another_file_returns_to_the_old_file() {
    use vibi::commands::lsp::jump_to_item;
    use vibi::editor::quickfix::QuickfixItem;
    let (a, b) = two_files("jump_back");
    fs::write(&a, "one\ntwo\nthree\nfour\n").expect("write");
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>3G", a.display()));
    let item = QuickfixItem {
        path: b.clone(),
        line: 0,
        col: 1,
        text: String::new(),
    };
    jump_to_item(&mut h.app.editor, &item);
    assert_eq!(h.app.editor.current().1.path.as_deref(), Some(b.as_path()));
    h.keys("<C-o>");
    assert_eq!(h.app.editor.current().1.path.as_deref(), Some(a.as_path()));
    assert_eq!(h.markup(), "one\ntwo\n|three\nfour\n");
    h.keys("<C-i>");
    assert_eq!(h.app.editor.current().1.path.as_deref(), Some(b.as_path()));
}

#[test]
fn enter_at_the_end_of_the_last_line_makes_a_numbered_line() {
    for (start, keys) in [
        ("foo\nba|r", "a<CR>"),
        ("foo\nba|r", "o"),
        ("foo\nba|r\n", "o"),
    ] {
        let mut h = Harness::new(start);
        h.keys(keys);
        let screen = h.screen();
        assert!(
            screen.lines().nth(2).is_some_and(|l| l.trim() == "3"),
            "{start:?} {keys:?}:\n{screen}"
        );
        h.keys("x<Esc>");
        assert_eq!(h.text(), "foo\nbar\nx\n", "{start:?} {keys:?}");
    }
}

#[test]
fn tildes_are_in_the_first_column() {
    let h = Harness::new("|a\n");
    let screen = h.screen();
    assert!(
        screen.lines().nth(1).is_some_and(|l| l.starts_with('~')),
        "{screen}"
    );
}

#[test]
fn ctrl_s_writes_in_normal_and_insert_mode() {
    let (a, _) = two_files("ctrl_s");
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>", a.display()));
    h.keys("ONEW<Esc><C-s>");
    assert_eq!(fs::read_to_string(&a).expect("file"), "NEW\naaa\n");
    h.keys("Gotail<C-s>");
    assert_eq!(h.app.editor.mode, vibi::editor::mode::Mode::Insert);
    assert_eq!(fs::read_to_string(&a).expect("file"), "NEW\naaa\ntail\n");
}

#[test]
fn bw_behaves_as_bd() {
    let mut h = open_both("bw");
    h.keys("x:bw<CR>");
    assert!(
        h.message().is_some_and(|m| m.starts_with("E89")),
        "{:?}",
        h.message()
    );
    h.keys(":bw!<CR>");
    assert_eq!(h.text(), "aaa\n", "the window shows the alternate buffer");
    h.keys(":ls<CR>");
    assert!(!h.message().unwrap_or_default().contains("b.txt"));
}
