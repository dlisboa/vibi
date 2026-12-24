//! Ex commands and file I/O. Files go in `target/test-tmp/<test name>/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use vibi::commands::ex::{find, parser::parse};
use vibi::editor::{ExRequest, LspAction};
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
    for s in ["filet", "filetype", "ft"] {
        assert_eq!(name(s), Some("filetype"), "{s}");
    }
    assert_eq!(name("fil"), None);
    assert_eq!(name("filepath"), Some("filepath"));
    assert_eq!(name("find-file"), Some("find-file"));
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
fn edit_bang_keeps_the_selection_for_gv() {
    let dir = tmp("reload_gv");
    let path = dir.join("a.txt");
    fs::write(&path, "foo\nbar\nbaz\nqux\n").expect("write");
    let mut h = open(&path);
    h.keys("jV<Esc>:e!<CR>ixx<Esc>ugvd");
    assert_eq!(h.text(), "foo\nbaz\nqux\n");
    h.keys("ggVj<Esc>ggdd:e!<CR>gvd");
    assert_eq!(h.text(), "bar\nbaz\nqux\n");
    // A block made with `$` still goes to the end of each line.
    h.keys(":e!<CR>GAxyz<Esc>:w<CR>gg<C-v>j$<Esc>:e!<CR>gvjjd");
    assert_eq!(h.text(), "\n\n\n\n");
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

#[test]
fn write_gives_a_buffer_with_no_path_its_language() {
    let dir = tmp("write_language");
    let mut h = Harness::new("|fn main() {}\n");
    h.keys(&format!(":w {}<CR>", dir.join("x.rs").display()));
    let doc = h.app.editor.current().1;
    assert_eq!(doc.language(), Some("rust"));
    assert!(doc.syntax.is_some());
}

#[test]
fn write_keeps_a_language_that_the_buffer_has() {
    let dir = tmp("write_keeps_language");
    let mut h = Harness::new("|x = 1\n");
    h.app.editor.current_mut().1.set_language(Some("python"));
    h.keys(&format!(":w {}<CR>", dir.join("x.rs").display()));
    assert_eq!(h.app.editor.current().1.language(), Some("python"));
    h.keys(&format!(":w {}<CR>", dir.join("other.txt").display()));
    assert_eq!(h.app.editor.current().1.language(), Some("python"));
}

#[test]
fn reload_detects_the_language_again() {
    let dir = tmp("reload_language");
    let path = dir.join("run");
    fs::write(&path, "echo hi\n").expect("write the test file");
    let mut h = open(&path);
    assert_eq!(h.app.editor.current().1.language(), None);
    fs::write(&path, "#!/bin/sh\necho hi\n").expect("write the test file");
    h.keys(":e<CR>");
    let doc = h.app.editor.current().1;
    assert_eq!(doc.language(), Some("shellscript"));
    assert!(doc.syntax.is_some());
}

#[test]
fn filetype_sets_language() {
    let mut h = Harness::new("a: 1|");
    h.keys(":filetype yaml<CR>");
    let doc = h.app.editor.current().1;
    assert_eq!(doc.language(), Some("yaml"));
    assert!(doc.syntax.is_some());
    assert_eq!(h.message().as_deref(), Some("filetype=yaml"));
    h.keys(":filetype<CR>");
    assert_eq!(h.message().as_deref(), Some("filetype=yaml"));
}

#[test]
fn filetype_alone_shows_an_empty_value() {
    let mut h = Harness::new("|a");
    h.keys(":filetype<CR>");
    assert_eq!(h.message().as_deref(), Some("filetype="));
}

#[test]
fn filetype_unknown_is_error() {
    let mut h = Harness::new("|a: 1");
    h.keys(":filetype nonsense<CR>");
    let message = h.message().expect("an error");
    assert!(
        message.starts_with("E474: Unknown filetype: nonsense (known: "),
        "{message}"
    );
    assert!(message.contains("yaml"), "{message}");
    assert_eq!(h.app.editor.current().1.language(), None);
}

#[test]
fn set_ft_forms() {
    let mut h = Harness::new("|{}");
    h.keys(":set ft=json<CR>");
    assert_eq!(h.app.editor.current().1.language(), Some("json"));
    h.keys(":set filetype=yaml<CR>");
    assert_eq!(h.app.editor.current().1.language(), Some("yaml"));
    h.keys(":set ft?<CR>");
    assert_eq!(h.message().as_deref(), Some("filetype=yaml"));
    h.keys(":set filetype<CR>");
    assert_eq!(h.message().as_deref(), Some("filetype=yaml"));
    h.keys(":ft json<CR>");
    assert_eq!(h.app.editor.current().1.language(), Some("json"));
    h.keys(":set ft=<CR>");
    let message = h.message().expect("an error");
    assert!(message.starts_with("E474: Invalid argument"), "{message}");
    h.keys(":set ft=nonsense<CR>");
    let message = h.message().expect("an error");
    assert!(message.starts_with("E474: Unknown filetype"), "{message}");
    assert_eq!(h.app.editor.current().1.language(), Some("json"));
    h.keys(":set ts=3 ft=yaml<CR>");
    assert_eq!(h.app.editor.config.options.tab_width, 3);
    assert_eq!(h.app.editor.current().1.language(), Some("yaml"));
}

#[test]
fn set_ft_takes_the_short_names_of_vim() {
    let mut h = Harness::new("|a\n");
    for (typed, id) in [
        ("sh", "shellscript"),
        ("bash", "shellscript"),
        ("js", "javascript"),
        ("tsx", "typescriptreact"),
        ("py", "python"),
        ("rs", "rust"),
        ("yml", "yaml"),
        ("md", "markdown"),
    ] {
        h.keys(&format!(":set ft={typed}<CR>"));
        assert_eq!(h.message(), Some(format!("filetype={id}")), "{typed}");
    }
}

#[test]
fn filetype_detect_restores() {
    let dir = tmp("filetype_detect");
    let path = dir.join("deploy.yaml.tpl");
    fs::write(&path, "a: 1\n").expect("write the test file");
    let mut h = Harness::new("");
    h.app.editor.config.filetypes.add(".yaml.tpl", "yaml");
    h.keys(&format!(":e {}<CR>", path.display()));
    assert_eq!(h.app.editor.current().1.language(), Some("yaml"));
    h.keys(":filetype json<CR>");
    assert_eq!(h.app.editor.current().1.language(), Some("json"));
    h.keys(":filetype detect<CR>");
    assert_eq!(h.app.editor.current().1.language(), Some("yaml"));
    assert_eq!(h.message().as_deref(), Some("filetype=yaml"));
}

#[test]
fn filetype_detect_without_a_path_gives_none() {
    let mut h = Harness::new("|a: 1");
    h.keys(":filetype yaml<CR>:filetype detect<CR>");
    let doc = h.app.editor.current().1;
    assert_eq!(doc.language(), None);
    assert!(doc.syntax.is_none());
    assert_eq!(h.message().as_deref(), Some("filetype="));
}

#[test]
fn reload_drops_the_filetype_override() {
    let dir = tmp("filetype_reload");
    let path = dir.join("x.json");
    fs::write(&path, "{}\n").expect("write the test file");
    let mut h = open(&path);
    h.keys(":filetype yaml<CR>:e<CR>");
    assert_eq!(h.app.editor.current().1.language(), Some("json"));
}

/// The override belongs to one buffer. A buffer with the same extension
/// keeps its language, its indent defaults and its comment tokens.
#[test]
fn filetype_override_is_per_buffer() {
    let dir = tmp("filetype_per_buffer");
    let (a, b) = (dir.join("a.js"), dir.join("b.js"));
    fs::write(&a, "x\n").expect("write the test file");
    fs::write(&b, "x\n").expect("write the test file");
    let mut h = open(&a);
    h.keys(&format!(":e {}<CR>:e {}<CR>", b.display(), a.display()));
    h.keys(":set ft=ruby<CR>gcc");
    let state = |h: &Harness| {
        let editor = &h.app.editor;
        let doc = editor.current().1;
        (
            doc.language(),
            editor.doc_tab_width(doc),
            editor.doc_expand_tab(doc),
        )
    };
    assert_eq!(state(&h), (Some("ruby"), 2, true));
    assert_eq!(h.text(), "# x\n");
    h.keys(&format!(":e! {}<CR>gcc", b.display()));
    assert_eq!(state(&h), (Some("javascript"), 4, false));
    assert_eq!(h.text(), "// x\n");
    h.keys(&format!(":e! {}<CR>", a.display()));
    assert_eq!(state(&h), (Some("ruby"), 2, true), "the override stays");
    let c = dir.join("c.js");
    h.keys(&format!(":e! {}<CR>", c.display()));
    assert_eq!(state(&h).0, Some("javascript"), "a buffer opened later");
}

#[test]
fn filetype_too_large() {
    let big = "a\n".repeat(vibi::syntax::MAX_BYTES / 2 + 1);
    let mut h = Harness::new(&format!("|{big}"));
    h.keys(":filetype json<CR>");
    let doc = h.app.editor.current().1;
    assert_eq!(doc.language(), Some("json"));
    assert!(doc.syntax.is_none());
    let message = h.message().expect("a message");
    assert!(message.contains("too large for syntax colors"), "{message}");
}

#[test]
fn filetype_survives_undo_and_edit() {
    let mut h = Harness::new("{\"a\": |1}");
    h.keys(":filetype json<CR>");
    h.keys("ix<Esc>");
    assert_eq!(h.text(), "{\"a\": x1}");
    let doc = h.app.editor.current().1;
    assert_eq!(doc.language(), Some("json"));
    assert!(doc.syntax.is_some());
    h.keys("u");
    assert_eq!(h.text(), "{\"a\": 1}");
    let doc = h.app.editor.current().1;
    assert_eq!(doc.language(), Some("json"));
    assert!(doc.syntax.is_some());
}

#[test]
fn filetype_change_requests_lsp_reattach() {
    let reattach = ExRequest::Lsp(LspAction::Reattach);
    let mut h = Harness::new("|{}");
    let editor = &mut h.app.editor;
    editor.set_filetype("json").expect("a known id");
    assert!(!editor.ex_requests.contains(&reattach), "no path");
    editor.current_mut().1.path = Some(PathBuf::from("/tmp/vibi-x.txt"));
    editor.set_filetype("json").expect("a known id");
    assert!(!editor.ex_requests.contains(&reattach), "same language");
    editor.set_filetype("yaml").expect("a known id");
    assert_eq!(editor.ex_requests, std::slice::from_ref(&reattach));
    editor.ex_requests.clear();
    editor.detect_filetype();
    assert_eq!(
        editor.ex_requests,
        std::slice::from_ref(&reattach),
        "yaml to none"
    );
    editor.ex_requests.clear();
    editor.detect_filetype();
    assert!(editor.ex_requests.is_empty(), "none to none");
}
