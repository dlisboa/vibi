//! Ex commands and file I/O. Files go in `target/test-tmp/<test name>/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use vibi::commands::ex::{find, parser::parse};
use vibi::testing::harness::Harness;

/// A new, empty directory for one test.
fn tmp(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create the test directory");
    dir
}

/// A harness with `path` open.
fn open(path: &Path) -> Harness {
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>", path.display()));
    h
}

#[test]
fn abbrev_matching() {
    let name = |s: &str| find(s).map(|c| c.name);
    for s in ["w", "wr", "wri", "write"] {
        assert_eq!(name(s), Some("write"), "{s}");
    }
    assert_eq!(name("writex"), None);
    assert_eq!(name("write-quit"), Some("wq"));
    assert_eq!(name("wq"), Some("wq"));
    assert_eq!(name("x"), Some("xit"));
    assert_eq!(name("exit"), Some("xit"));
    assert_eq!(name("write-quit-if-modified"), Some("xit"));
    assert_eq!(name("q"), Some("quit"));
    assert_eq!(name("qa"), Some("qall"));
    assert_eq!(name("quit-all"), Some("qall"));
    assert_eq!(name("e"), Some("edit"));
    assert_eq!(name("open"), Some("edit"));
    assert_eq!(name(""), None);
}

#[test]
fn parse_range_name_bang_args() {
    let p = parse(":42");
    assert_eq!((p.range_text.as_str(), p.name.as_str()), ("42", ""));
    let p = parse("w! some file.txt");
    assert_eq!(
        (p.name.as_str(), p.bang, p.args.as_str()),
        ("w", true, "some file.txt")
    );
    let p = parse("  write-quit  ");
    assert_eq!(
        (p.name.as_str(), p.bang, p.args.as_str()),
        ("write-quit", false, "")
    );
}

#[test]
fn open_shows_line_and_byte_counts() {
    let dir = tmp("open_counts");
    let path = dir.join("a.txt");
    fs::write(&path, "one\ntwo\n").expect("write");
    let h = open(&path);
    assert_eq!(h.text(), "one\ntwo\n");
    assert_eq!(h.message().as_deref(), Some("\"a.txt\" 2L, 8B"));
    assert!(h.screen().contains("a.txt"));
}

#[test]
fn write_and_reload() {
    let dir = tmp("write_reload");
    let path = dir.join("a.txt");
    fs::write(&path, "abc\n").expect("write");
    let mut h = open(&path);
    h.keys("x:w<CR>");
    assert_eq!(fs::read_to_string(&path).expect("read"), "bc\n");
    assert_eq!(h.message().as_deref(), Some("\"a.txt\" 1L, 3B written"));
    assert!(!h.screen().contains("[+]"));
}

#[test]
fn save_preserves_final_newline() {
    let dir = tmp("final_newline");
    let without = dir.join("without.txt");
    fs::write(&without, "a\nb").expect("write");
    open(&without).keys("x:w<CR>");
    assert_eq!(fs::read_to_string(&without).expect("read"), "\nb");
    let with = dir.join("with.txt");
    fs::write(&with, "a\nb\n").expect("write");
    open(&with).keys("x:w<CR>");
    assert_eq!(fs::read_to_string(&with).expect("read"), "\nb\n");
}

#[test]
fn new_buffer_gets_a_final_newline() {
    let dir = tmp("new_buffer");
    let path = dir.join("new.txt");
    let mut h = Harness::new("");
    h.keys(&format!("iabc<Esc>:w {}<CR>", path.display()));
    assert_eq!(fs::read_to_string(&path).expect("read"), "abc\n");
    assert!(h.screen().contains("new.txt"), "the buffer takes the name");
}

#[test]
fn save_preserves_crlf() {
    let dir = tmp("crlf");
    let path = dir.join("dos.txt");
    fs::write(&path, "a\r\nb\r\n").expect("write");
    let mut h = open(&path);
    assert_eq!(h.text(), "a\nb\n");
    h.keys("ox<Esc>:w<CR>");
    assert_eq!(fs::read_to_string(&path).expect("read"), "a\r\nx\r\nb\r\n");
}

#[test]
fn write_keeps_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tmp("permissions");
    let path = dir.join("run.sh");
    fs::write(&path, "echo\n").expect("write");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    open(&path).keys("x:w<CR>");
    let mode = fs::metadata(&path).expect("stat").permissions().mode() & 0o777;
    assert_eq!(mode, 0o755);
    assert!(!dir.join("run.sh.vibi-tmp").exists(), "no temp file stays");
}

#[test]
fn quit_refuses_when_modified() {
    let mut h = Harness::new("|abc");
    h.keys("x:q<CR>");
    assert!(!h.app.editor.should_quit);
    assert_eq!(
        h.message().as_deref(),
        Some("E37: No write since last change (add ! to override)")
    );
    h.keys(":q!<CR>");
    assert!(h.app.editor.should_quit);
}

#[test]
fn quit_unmodified_and_quit_all() {
    let mut h = Harness::new("|abc");
    h.keys(":quit<CR>");
    assert!(h.app.editor.should_quit);
    let mut h = Harness::new("|abc");
    h.keys(":quit-all<CR>");
    assert!(h.app.editor.should_quit);
}

#[test]
fn wq_writes_and_quits() {
    let dir = tmp("wq");
    let path = dir.join("a.txt");
    fs::write(&path, "abc\n").expect("write");
    let mut h = open(&path);
    h.keys("x:wq<CR>");
    assert_eq!(fs::read_to_string(&path).expect("read"), "bc\n");
    assert!(h.app.editor.should_quit);
}

#[test]
fn xit_writes_only_when_modified() {
    let dir = tmp("xit");
    let path = dir.join("a.txt");
    fs::write(&path, "abc\n").expect("write");
    let before = fs::metadata(&path)
        .and_then(|m| m.modified())
        .expect("mtime");
    std::thread::sleep(Duration::from_millis(20));
    let mut h = open(&path);
    h.keys(":x<CR>");
    assert!(h.app.editor.should_quit);
    let after = fs::metadata(&path)
        .and_then(|m| m.modified())
        .expect("mtime");
    assert_eq!(before, after, "an unmodified buffer is not written");

    let mut h = open(&path);
    h.keys("x:x<CR>");
    assert!(h.app.editor.should_quit);
    assert_eq!(fs::read_to_string(&path).expect("read"), "bc\n");
}

#[test]
fn edit_missing_file_opens_as_new() {
    let dir = tmp("missing");
    let path = dir.join("new.txt");
    let mut h = open(&path);
    assert_eq!(h.text(), "");
    assert_eq!(h.message().as_deref(), Some("\"new.txt\" [New]"));
    h.keys("ihi<Esc>:w<CR>");
    assert_eq!(fs::read_to_string(&path).expect("read"), "hi\n");
}

#[test]
fn edit_other_file_keeps_the_modified_buffer() {
    let dir = tmp("edit_modified");
    let path = dir.join("b.txt");
    fs::write(&path, "b\n").expect("write");
    let mut h = Harness::new("|abc");
    h.keys(&format!("x:e {}<CR>", path.display()));
    assert_eq!(
        h.text(),
        "b\n",
        "as in Neovim (hidden is on), the modified buffer stays loaded"
    );
    h.keys(":q<CR>");
    assert!(
        !h.app.editor.should_quit,
        "a hidden modified buffer blocks :q"
    );
    assert!(h.message().is_some_and(|m| m.starts_with("E37")));
}

#[test]
fn reload_refuses_when_modified() {
    let dir = tmp("reload_modified");
    let path = dir.join("a.txt");
    fs::write(&path, "abc\n").expect("write");
    let mut h = open(&path);
    h.keys("x:e<CR>");
    assert_eq!(h.text(), "bc\n");
    assert!(h.message().is_some_and(|m| m.starts_with("E37")));
}

#[test]
fn edit_bang_reloads() {
    let dir = tmp("reload");
    let path = dir.join("a.txt");
    fs::write(&path, "abc\n").expect("write");
    let mut h = open(&path);
    h.keys("x:e!<CR>");
    assert_eq!(h.text(), "abc\n");
}

#[test]
fn edit_directory_and_bad_utf8_are_errors() {
    let dir = tmp("errors");
    let mut h = Harness::new("|keep");
    h.keys(&format!(":e {}<CR>", dir.display()));
    assert!(
        h.message().is_some_and(|m| m.ends_with("is a directory")),
        "{:?}",
        h.message()
    );
    let bin = dir.join("bin");
    fs::write(&bin, [0xff, 0xfe, 0x00]).expect("write");
    h.keys(&format!(":e {}<CR>", bin.display()));
    assert!(
        h.message()
            .is_some_and(|m| m.ends_with("is not valid UTF-8"))
    );
    assert_eq!(h.text(), "keep", "the buffer is kept after an error");
}

#[test]
fn write_errors_are_messages() {
    let mut h = Harness::new("|abc");
    h.keys("x:w /nonexistent-dir/x.txt<CR>");
    assert!(
        h.message().is_some_and(|m| m.contains("E212")),
        "{:?}",
        h.message()
    );
    assert!(h.screen().contains("[+]"), "the buffer is still modified");
    h.keys(":w<CR>");
    assert_eq!(h.message().as_deref(), Some("E32: No file name"));
}

#[test]
fn write_detects_external_change() {
    let dir = tmp("external");
    let path = dir.join("a.txt");
    fs::write(&path, "abc\n").expect("write");
    let mut h = open(&path);
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&path, "changed\n").expect("write");
    h.keys("x:w<CR>");
    assert!(
        h.message()
            .is_some_and(|m| m.starts_with("WARNING: The file has been changed"))
    );
    assert_eq!(fs::read_to_string(&path).expect("read"), "changed\n");
    h.keys(":w!<CR>");
    assert_eq!(fs::read_to_string(&path).expect("read"), "bc\n");
}

#[test]
fn goto_line_number() {
    let mut h = Harness::new("|a\nb\n  c\nd");
    h.keys(":3<CR>");
    assert_eq!(h.markup(), "a\nb\n  |c\nd");
}

#[test]
fn unknown_command_and_bad_bang() {
    let mut h = Harness::new("|a");
    h.keys(":foo<CR>");
    assert_eq!(
        h.message().as_deref(),
        Some("E492: Not an editor command: foo")
    );
    h.keys(":qa!x<CR>");
    assert!(h.message().is_some());
}

/// The ex commands that are hidden: the code stays, but nothing can run
/// them (`commands::ex::HIDDEN`).
const HIDDEN: [&str; 3] = ["copen", "cnext", "cprevious"];

#[test]
fn hidden_commands_are_not_found_by_any_name() {
    use vibi::commands::ex::{ALL_COMMANDS, EX_COMMANDS, HIDDEN as LIST, hidden_commands};
    assert_eq!(LIST, HIDDEN);
    for name in [
        "copen",
        "cope",
        "quickfix-list",
        "cnext",
        "cn",
        "quickfix-next",
        "cprevious",
        "cp",
        "cprev",
        "quickfix-prev",
    ] {
        assert!(find(name).is_none(), ":{name} is hidden");
    }
    for name in HIDDEN {
        assert!(
            EX_COMMANDS.iter().all(|c| c.name != name),
            "{name} is not listed"
        );
        assert!(
            ALL_COMMANDS.iter().any(|c| c.name == name),
            "{name} stays in the code"
        );
    }
    let hidden: Vec<&str> = hidden_commands().iter().map(|c| c.name).collect();
    assert_eq!(hidden, HIDDEN);
    // The neighbors work as before.
    assert_eq!(find("wq").map(|c| c.name), Some("wq"));
    assert_eq!(find("wqa").map(|c| c.name), Some("wqall"));
    assert_eq!(find("xa").map(|c| c.name), Some("wqall"));
}

#[test]
fn a_hidden_command_is_an_unknown_command() {
    let mut h = Harness::new("hello\n");
    for (typed, name) in [(":copen", "copen"), (":cn", "cn"), (":cprev", "cprev")] {
        h.keys(&format!("{typed}<CR>"));
        assert_eq!(
            h.message(),
            Some(format!("E492: Not an editor command: {name}")),
            "{typed}"
        );
    }
    assert!(!h.app.editor.should_quit);
}

#[test]
fn hidden_commands_are_not_offered_or_documented() {
    let mut h = Harness::new("hello\n");
    h.keys(":cop<Tab>");
    assert!(!h.screen().contains("copen"), "{}", h.screen());
    h.keys("<Esc>:help :copen<CR>");
    assert!(h.message().is_some_and(|m| m.starts_with("E149")));
}

#[test]
fn set_alone_lists_the_on_off_options() {
    use vibi::commands::ex::set::{OPTION_SPECS, OptionKind};

    let mut h = Harness::new("|a\n");
    h.keys(":set nowrap noautopairs<CR>");
    h.keys(":set<CR>");
    let message = h.message().expect("a listing");
    let lines: Vec<&str> = message.lines().collect();
    let bools: Vec<_> = OPTION_SPECS
        .iter()
        .filter(|o| matches!(o.kind, OptionKind::Bool(..)))
        .collect();
    assert_eq!(lines.len(), bools.len() + 1, "a header and one row each");
    for spec in &bools {
        assert!(
            lines.iter().any(|l| l.contains(spec.name)),
            "{} is listed",
            spec.name
        );
    }
    assert!(
        !message.contains("tabstop"),
        "number options are not listed"
    );
    let row = |name: &str| *lines.iter().find(|l| l.contains(name)).expect("a row");
    assert!(row("autopairs").starts_with("off"));
    assert!(row("cursorline").starts_with("on "));
}
