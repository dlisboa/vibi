//! Crash recovery: the panic hook saves the unsaved buffers, and
//! `:recover` loads them. `tests/e2e_pty.rs` tests a real panic.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use vibi::editor::recovery::{self, find};
use vibi::testing::harness::Harness;

/// An empty directory for the test `name`, and a file `a.txt` in it.
fn setup(name: &str, text: &str) -> (PathBuf, PathBuf) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp/recovery")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let file = dir.join("a.txt");
    fs::write(&file, text).expect("write the file");
    (dir.join("recovery"), file)
}

/// A new vibi with `file` open. It keeps recovery files in `dir`.
fn open(dir: &Path, file: &Path) -> Harness {
    let mut h = Harness::with_size("", 100, 12);
    h.app.editor.recovery_dir = Some(dir.to_path_buf());
    let message = h.app.editor.open_path(file).expect("the file opens");
    h.app.editor.set_info(message);
    h
}

/// Do what the panic hook does with the buffers of `h`.
fn crash(dir: &Path, h: &Harness) -> Vec<PathBuf> {
    recovery::save(dir, &recovery::unsaved(&h.app.editor))
        .into_iter()
        .map(|saved| saved.expect("the recovery file is written"))
        .collect()
}

fn text(h: &Harness) -> String {
    h.app.editor.current().1.text.to_string()
}

fn message(h: &Harness) -> String {
    h.message().unwrap_or_default()
}

#[test]
fn only_buffers_with_unsaved_text_are_saved() {
    let (dir, file) = setup("only_unsaved", "one\n");
    let mut h = open(&dir, &file);
    assert!(crash(&dir, &h).is_empty(), "no change, no file");
    assert!(!dir.exists(), "no change, no directory");
    h.keys("x");
    assert_eq!(crash(&dir, &h).len(), 1);
    h.keys("u");
    assert!(crash(&dir, &h).is_empty(), "the undo gives the saved text");
}

#[test]
fn text_of_an_open_insert_session_is_saved() {
    let (dir, file) = setup("insert_session", "one\n");
    let mut h = open(&dir, &file);
    h.keys("inew ");
    let saved = crash(&dir, &h);
    assert_eq!(fs::read_to_string(&saved[0]).expect("read"), "new one\n");
}

#[test]
fn recover_loads_the_text_and_a_write_deletes_the_file() {
    let (dir, file) = setup("load", "one\n");
    let mut h = open(&dir, &file);
    h.keys("Atwo<Esc>");
    let saved = crash(&dir, &h);
    assert_eq!(fs::read_to_string(&file).expect("read"), "one\n");

    let mut h = open(&dir, &file);
    assert!(message(&h).contains(":recover"), "{}", message(&h));
    assert_eq!(text(&h), "one\n", "the text loads only on request");
    h.keys(":recover<CR>");
    assert_eq!(text(&h), "onetwo\n");
    assert!(h.app.editor.any_modified());
    assert!(saved[0].exists(), "the file stays until a write");
    h.keys("u");
    assert_eq!(text(&h), "one\n", "one undo gives the text on disk");
    h.keys("<C-r>:w<CR>");
    assert_eq!(fs::read_to_string(&file).expect("read"), "onetwo\n");
    assert!(!saved[0].exists());
    assert!(!message(&open(&dir, &file)).contains(":recover"));
}

#[test]
fn a_write_without_recover_keeps_the_offer() {
    let (dir, file) = setup("keep_offer", "one\n");
    let mut h = open(&dir, &file);
    h.keys("x");
    crash(&dir, &h);
    let mut h = open(&dir, &file);
    h.keys("Ab<Esc>:w<CR>");
    assert!(message(&open(&dir, &file)).contains(":recover"));
    h.keys(":e!<CR>");
    assert!(message(&h).contains(":recover"), "a reload offers it too");
    h.keys(":recover<CR>:w ");
    h.keys(&format!(
        "{}<CR>",
        file.with_file_name("copy.txt").display()
    ));
    assert!(
        find(&dir, &file).is_some(),
        "a write to another file does not count"
    );
}

#[test]
fn recover_bang_deletes_the_newest_and_offers_the_older() {
    let (dir, file) = setup("bang", "one\n");
    let mut h = open(&dir, &file);
    h.keys("x");
    let old = crash(&dir, &h);
    std::thread::sleep(std::time::Duration::from_millis(5));
    h.keys("x");
    let new = crash(&dir, &h);
    assert_eq!(find(&dir, &file).as_deref(), Some(new[0].as_path()));

    let mut h = open(&dir, &file);
    h.keys(":recover!<CR>");
    assert!(!new[0].exists());
    assert!(old[0].exists());
    assert!(message(&h).contains(":recover"), "{}", message(&h));
    h.keys(":recover!<CR>");
    assert!(!old[0].exists());
    h.keys(":recover<CR>");
    assert_eq!(message(&h), "No recovered text for this buffer");
}

#[test]
fn a_crash_after_recover_replaces_the_old_file() {
    let (dir, file) = setup("replace", "one\n");
    let mut h = open(&dir, &file);
    h.keys("x");
    let first = crash(&dir, &h);
    let mut h = open(&dir, &file);
    h.keys(":recover<CR>x");
    let second = crash(&dir, &h);
    assert!(!first[0].exists());
    assert_eq!(fs::read_to_string(&second[0]).expect("read"), "e\n");
}

#[test]
fn a_file_that_does_not_exist_yet_is_recovered() {
    let (dir, file) = setup("new_file", "");
    let file = file.with_file_name("new.txt");
    let mut h = open(&dir, &file);
    h.keys("ihi");
    crash(&dir, &h);
    let mut h = open(&dir, &file);
    h.keys(":recover<CR>");
    assert_eq!(text(&h), "hi");
}

#[test]
fn a_symlink_finds_the_text_of_its_target() {
    let (dir, file) = setup("symlink", "one\n");
    let link = file.with_file_name("link.txt");
    std::os::unix::fs::symlink(&file, &link).expect("symlink");
    let mut h = open(&dir, &file);
    h.keys("x");
    crash(&dir, &h);
    assert!(find(&dir, &link).is_some());
}

#[test]
fn line_endings_survive() {
    let (dir, file) = setup("crlf", "one\r\ntwo\r\n");
    let mut h = open(&dir, &file);
    h.keys("x");
    let saved = crash(&dir, &h);
    assert_eq!(
        fs::read_to_string(&saved[0]).expect("read"),
        "ne\r\ntwo\r\n"
    );
    let mut h = open(&dir, &file);
    h.keys(":recover<CR>");
    assert_eq!(text(&h), "ne\ntwo\n");
}

#[test]
fn a_buffer_without_a_name_is_saved() {
    let (dir, _) = setup("no_name", "");
    let mut h = Harness::new("");
    h.keys("inotes");
    let saved = crash(&dir, &h);
    assert_eq!(fs::read_to_string(&saved[0]).expect("read"), "notes");
}

#[test]
fn only_the_user_can_read_the_files() {
    let (dir, file) = setup("mode", "secret\n");
    let mut h = open(&dir, &file);
    h.keys("x");
    let saved = crash(&dir, &h);
    let mode = |p: &Path| fs::metadata(p).expect("stat").permissions().mode() & 0o777;
    assert_eq!(mode(&saved[0]), 0o600);
    assert_eq!(mode(&dir), 0o700);
}

#[test]
fn a_very_long_file_name_is_saved() {
    let (dir, file) = setup("long_name", "");
    let file = file.with_file_name(format!("{}.txt", "é".repeat(120)));
    let mut h = open(&dir, &file);
    h.keys("ihi");
    crash(&dir, &h);
    assert!(find(&dir, &file).is_some());
}

#[test]
fn a_failed_save_gives_an_error_and_no_panic() {
    let (dir, file) = setup("failed", "one\n");
    fs::write(&dir, "a file, not a directory").expect("write");
    let mut h = open(&dir, &file);
    h.keys("x");
    let result = recovery::save(&dir, &recovery::unsaved(&h.app.editor));
    assert!(result[0].is_err());
}
