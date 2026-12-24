//! Registers: unnamed, 0, 1-9, -, a-z, A-Z (append), _, and the read-only
//! registers.

use vibi::testing::harness::Harness;

#[track_caller]
fn case(before: &str, keys: &str, after: &str) {
    let mut h = Harness::new(before);
    h.keys(keys);
    assert_eq!(h.markup(), after, "{keys:?} on {before:?}");
}

fn reg(h: &Harness, name: char) -> Option<String> {
    h.app.editor.registers.get(Some(name)).map(|y| y.text)
}

#[test]
fn yank_goes_to_0_and_unnamed() {
    let mut h = Harness::new("|foo bar");
    h.keys("yiwwdiw");
    assert_eq!(reg(&h, '0').as_deref(), Some("foo"));
    assert_eq!(reg(&h, '"').as_deref(), Some("bar"));
    h.keys("\"0P");
    assert_eq!(h.text(), "foofoo ");
}

#[test]
fn delete_line_shifts_numbered() {
    let mut h = Harness::new("|a\nb\nc\nd");
    h.keys("dddddd");
    assert_eq!(reg(&h, '1').as_deref(), Some("c\n"));
    assert_eq!(reg(&h, '2').as_deref(), Some("b\n"));
    assert_eq!(reg(&h, '3').as_deref(), Some("a\n"));
}

#[test]
fn small_delete_to_minus() {
    let mut h = Harness::new("|foo bar");
    h.keys("dw");
    assert_eq!(reg(&h, '-').as_deref(), Some("foo "));
    assert_eq!(reg(&h, '1'), None);
}

#[test]
fn named_and_append() {
    let mut h = Harness::new("|foo bar");
    h.keys("\"ayiww\"Ayiw");
    assert_eq!(reg(&h, 'a').as_deref(), Some("foobar"));
    h.keys("0\"aP");
    assert_eq!(h.text(), "foobarfoo bar");
}

#[test]
fn append_linewise_to_named() {
    let mut h = Harness::new("|a\nb");
    h.keys("\"ayyj\"Ayy");
    assert_eq!(reg(&h, 'a').as_deref(), Some("a\nb\n"));
}

#[test]
fn blackhole_keeps_unnamed() {
    let mut h = Harness::new("|foo bar");
    h.keys("yiww\"_diw0P");
    assert_eq!(h.text(), "foofoo ");
}

#[test]
fn visual_with_register() {
    let mut h = Harness::new("|abc");
    h.keys("vl\"by");
    assert_eq!(reg(&h, 'b').as_deref(), Some("ab"));
}

#[test]
fn read_only_registers() {
    let mut h = Harness::new("|x");
    h.keys("ihello<Esc>/x<CR>:3<CR>");
    assert_eq!(reg(&h, '.').as_deref(), Some("hello"));
    assert_eq!(reg(&h, '/').as_deref(), Some("x"));
    assert_eq!(reg(&h, ':').as_deref(), Some("3"));
}

#[test]
fn paste_from_named() {
    case("|one two", "\"zyiwwviw\"zp", "one on|e");
}

#[test]
fn clipboard_is_private_without_a_terminal() {
    let mut first = Harness::new("|one");
    first.keys("\"+yy\"*p");
    assert_eq!(
        first.text(),
        "one\none",
        "+ and * are one linewise clipboard"
    );
    let mut second = Harness::new("|two");
    second.keys("\"+p");
    assert_eq!(second.text(), "two", "no text from another editor");
}

#[test]
#[ignore = "touches the real macOS clipboard"]
fn clipboard_roundtrip() {
    let mut h = Harness::new("|vibi-clipboard-test");
    h.app.editor.registers.system_clipboard = true;
    h.keys("\"+yiw\"+P");
    assert_eq!(h.text(), "vibi-clipboard-testvibi-clipboard-test");
}
