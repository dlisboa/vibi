//! Buffers that are not modifiable: help pages, read-only files and the
//! log of a language server. Keys, ex commands and events that change
//! the text fail with a message. Movement, yank, search and the other
//! ex commands still work.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use vibi::editor::mode::Mode;
use vibi::event::Event;
use vibi::testing::harness::Harness;

const REFUSED: &str = "Buffer is not modifiable";

/// A new file with `text` in a new directory, with mode `mode`.
fn file(name: &str, text: &str, mode: u32) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp/modifiable")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let path = dir.join("file.txt");
    fs::write(&path, text).expect("write");
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).expect("chmod");
    path
}

/// A harness that shows a read-only file with `text`.
fn read_only(name: &str, text: &str) -> Harness {
    let path = file(name, text, 0o444);
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>", path.display()));
    assert!(!h.app.editor.current().1.modifiable);
    h
}

/// Send `keys` and check that the text and the cursor did not change,
/// the mode is normal and the message is `REFUSED`.
fn assert_refused(h: &mut Harness, keys: &str) {
    let before = h.markup();
    h.keys("<Esc>");
    h.app.editor.message = None;
    h.keys(keys);
    assert_eq!(h.markup(), before, "{keys} changed the buffer");
    assert_eq!(h.mode(), Mode::Normal, "{keys} left normal mode");
    assert_eq!(h.message().as_deref(), Some(REFUSED), "{keys}");
}

#[test]
fn a_file_the_user_can_write_is_modifiable() {
    let path = file("writable", "abc\n", 0o644);
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>", path.display()));
    assert!(h.app.editor.current().1.modifiable);
    h.keys("ix<Esc>");
    assert_eq!(h.text(), "xabc\n");
}

#[test]
fn a_new_buffer_is_modifiable() {
    let h = Harness::new("abc");
    assert!(h.app.editor.current().1.modifiable);
}

#[test]
fn read_only_file_refuses_insert_and_edits() {
    let mut h = read_only("keys", "one two\nthree\n");
    for keys in [
        "i", "a", "I", "A", "o", "O", "R", "x", "X", "D", "C", "siw)", "S(", "dd", "dw", "cw",
        "cc", ">>", "<<", "==", "gUw", "~", "rx", "J", "gJ", "p", "P", "u", "<C-r>", "<C-a>",
        "<C-x>", "gi", "gcc", "ds(", "siw(", "!!", "vd", "vc", "vU", "vp", "Vr-", "VJ", "V>",
        "Vgc", "vgc", "<C-v>I",
    ] {
        assert_refused(&mut h, keys);
    }
}

#[test]
fn read_only_file_refuses_edit_ex_commands() {
    let mut h = read_only("ex", "one\ntwo\n");
    for line in [
        ":d<CR>",
        ":m1<CR>",
        ":t1<CR>",
        ":1,2j<CR>",
        ":s/one/1/<CR>",
        ":&<CR>",
        ":><CR>",
        ":<lt><CR>",
        ":r !echo hi<CR>",
        ":1,2!sort<CR>",
        ":format<CR>",
    ] {
        assert_refused(&mut h, line);
    }
}

#[test]
fn read_only_file_refuses_search_operators_and_paste() {
    let mut h = read_only("search_op", "one two\n");
    assert_refused(&mut h, "d/two<CR>");
    h.app.handle_event(Event::Paste("XY".into()));
    assert_eq!(h.text(), "one two\n");
    assert_eq!(h.message().as_deref(), Some(REFUSED));
}

#[test]
fn read_only_file_allows_movement_yank_search_and_ex() {
    let mut h = read_only("allowed", "one two\nthree\n");
    h.keys("wyw");
    assert_eq!(h.markup(), "one |two\nthree\n");
    assert_eq!(
        h.app.editor.registers.get(None).map(|y| y.text),
        Some("two".into())
    );
    h.keys("j0yy/two<CR>");
    assert_eq!(h.markup(), "one |two\nthree\n");
    h.keys("vjy");
    assert_eq!(h.mode(), Mode::Normal);
    h.keys(":set nu<CR>");
    assert!(h.app.editor.config.options.number);
    h.keys(":2<CR>");
    assert_eq!(h.markup(), "one two\n|three\n");
    h.keys(":y<CR>");
    assert_eq!(h.message(), None);
}

#[test]
fn dot_does_not_replay_a_change_in_a_read_only_file() {
    let path = file("dot", "one\n", 0o444);
    let mut h = Harness::new("|abc");
    h.keys("ixy<Esc>");
    h.keys(&format!(":e {}<CR>", path.display()));
    assert_refused(&mut h, ".");
}

#[test]
fn a_macro_stops_at_a_refused_key() {
    let path = file("macro", "one two three\n", 0o444);
    let mut h = Harness::new("|abc");
    h.keys("qqiw w<Esc>q");
    h.keys(&format!(":e {}<CR>", path.display()));
    h.keys("@q");
    assert_eq!(
        h.markup(),
        "|one two three\n",
        "the keys after i did not run"
    );
    assert_eq!(h.message().as_deref(), Some(REFUSED));
}

#[test]
fn help_page_is_not_modifiable() {
    let mut h = Harness::new("abc");
    h.keys(":help dd<CR>");
    assert!(h.app.editor.current().1.help.is_some());
    assert!(!h.app.editor.current().1.modifiable);
    assert_refused(&mut h, "i");
    assert_refused(&mut h, "dd");
    h.app.editor.message = None;
    h.keys("jyy");
    assert_eq!(h.message(), None);
}

#[test]
fn the_server_log_is_not_modifiable() {
    let path = file("log", "a log line\n", 0o644);
    let mut h = Harness::new("");
    let message = h.app.editor.open_unmodifiable(&path).expect("open");
    assert!(message.contains("file.txt"), "{message}");
    assert!(!h.app.editor.current().1.modifiable);
    assert_refused(&mut h, "i");
    h.keys(":e!<CR>");
    assert!(
        !h.app.editor.current().1.modifiable,
        "a reload keeps the flag"
    );
}

#[test]
fn ctrl_o_does_not_return_to_insert_in_a_help_page() {
    let mut h = Harness::new("abc");
    h.keys("i<C-o>:help dd<CR>j");
    assert!(h.app.editor.current().1.help.is_some());
    assert_eq!(h.mode(), Mode::Normal);
}

#[test]
fn a_click_in_a_help_window_ends_insert_mode() {
    use vibi::input::mouse::{MouseEvent, MouseKind};
    let mut h = Harness::with_size("abc", 40, 12);
    h.app.editor.config.options.mouse = true;
    h.keys(":help dd<CR><C-w>pix");
    assert_eq!(h.mode(), Mode::Insert);
    let down = MouseEvent {
        kind: MouseKind::Down,
        x: 6,
        y: 6,
    };
    h.app.handle_event(Event::Mouse(down));
    assert!(h.app.editor.current().1.help.is_some());
    assert_eq!(h.mode(), Mode::Normal);
    h.keys("<C-w>p");
    assert_eq!(h.text(), "xabc");
    h.keys("u");
    assert_eq!(
        h.text(),
        "abc",
        "the insert session ended in its own buffer"
    );
}

#[test]
fn insert_mode_ends_when_the_buffer_is_not_modifiable() {
    // As after `<C-o>gd` or `<C-o>` and a picker: the jump to a
    // read-only file comes after the return to insert mode.
    let mut h = Harness::new("|abc");
    h.keys("ix");
    h.app.editor.current_mut().1.modifiable = false;
    h.keys("y");
    assert_eq!(h.text(), "xabc");
    assert_eq!(h.mode(), Mode::Normal);
    assert_eq!(h.message().as_deref(), Some(REFUSED));
    h.keys("u");
    assert_eq!(h.text(), "xabc", "u is refused too");
}

#[test]
fn help_modifiable_finds_the_buffers_page() {
    let mut h = Harness::new("");
    h.keys(":help modifiable<CR>");
    assert_eq!(h.app.editor.current().1.help.as_deref(), Some("Buffers"));
}
