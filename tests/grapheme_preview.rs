//! Grapheme clusters, live `:s` preview, and start screen tests (Task 3.8).

use vibi::testing::harness::Harness;

#[test]
fn x_deletes_whole_emoji_family() {
    let mut h = Harness::new("|👨‍👩‍👧‍👦a\n");
    h.keys("x");
    assert_eq!(h.text(), "a\n");
}

#[test]
fn combining_accent_single_step() {
    let mut h = Harness::new("|e\u{0301}x\n");
    h.keys("l");
    assert_eq!(
        h.app.editor.current().0.cursors.primary().pos,
        2,
        "one l steps over base + combining accent"
    );
    h.keys("h");
    assert_eq!(h.app.editor.current().0.cursors.primary().pos, 0);
    h.keys("x");
    assert_eq!(h.text(), "x\n");
}

#[test]
fn l_over_flag_emoji() {
    let mut h = Harness::new("|🇧🇷x\n");
    h.keys("l");
    assert_eq!(
        h.app.editor.current().0.cursors.primary().pos,
        2,
        "one l steps over both regional indicators"
    );
    h.keys("h");
    assert_eq!(h.app.editor.current().0.cursors.primary().pos, 0);
}

#[test]
fn s_preview_does_not_modify() {
    let mut h = Harness::with_size("|foo one\nfoo two\n", 40, 8);
    h.keys(":%s/foo/BAR");
    let screen = h.screen();
    assert!(screen.contains("BAR one"), "preview shown:\n{screen}");
    assert!(screen.contains("BAR two"), "preview shown:\n{screen}");
    assert_eq!(
        h.text(),
        "foo one\nfoo two\n",
        "buffer unchanged until <CR>"
    );

    h.keys("<Esc>");
    assert_eq!(
        h.text(),
        "foo one\nfoo two\n",
        "buffer still unchanged on Esc"
    );
    assert!(h.screen().contains("foo one"));
}

#[test]
fn s_preview_snapshot() {
    let mut h = Harness::with_size("|let foo = 1;\nlet bar = foo + 2;\n", 48, 8);
    h.keys(":%s/foo/count/g");
    h.assert_screen("p3_s_preview");
}

#[test]
fn start_screen_snapshot() {
    let mut h = Harness::with_size("|", 64, 18);
    h.app.editor.show_start_screen = true;
    h.app.render().expect("render");
    h.assert_screen("p3_start_screen");

    // Disappears on first edit.
    h.keys("ihello<Esc>");
    assert!(!h.app.editor.show_start_screen);
    assert!(h.screen().contains("hello"));
}

#[test]
fn start_screen_shows_over_the_empty_buffer_and_survives_a_colon() {
    let mut h = Harness::with_size("|", 64, 18);
    h.app.editor.show_start_screen = true;
    h.app.render().expect("render");
    let screen = h.screen();
    assert!(screen.contains("vibi 1.1.0"), "{screen}");
    assert_eq!(screen.lines().next().map(str::trim), Some("1"), "{screen}");
    assert!(screen.contains("\n~"), "tilde rows behind it: {screen}");
    h.keys(":");
    assert!(h.screen().contains("vibi 1.1.0"), "`:` keeps the screen");
    h.keys("<Esc>");
    assert!(h.screen().contains("vibi 1.1.0"));
    h.keys("ia<Esc>");
    assert!(!h.screen().contains("vibi 1.1.0"), "an edit removes it");
}
