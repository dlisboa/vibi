//! The which-key popup: after a prefix key and a delay, the next keys.

use vibi::testing::harness::Harness;

#[test]
fn which_key_appears_after_delay() {
    let mut h = Harness::with_size("|a\nb\n", 60, 16);
    h.keys("g");
    assert!(!h.screen().contains("goto"));
    h.tick(300);
    let screen = h.screen();
    assert!(screen.contains("goto"), "{screen}");
    assert!(screen.contains("First line"), "{screen}");
}

#[test]
fn which_key_not_shown_if_fast() {
    let mut h = Harness::with_size("|a\nb\n", 60, 16);
    h.keys("g");
    h.tick(100);
    assert!(!h.screen().contains("goto"));
}

#[test]
fn which_key_closes_and_key_runs() {
    let mut h = Harness::with_size("a\n|b\n", 60, 16);
    h.keys("g");
    h.tick(400);
    h.keys("g");
    assert_eq!(h.markup(), "|a\nb\n");
    assert!(!h.screen().contains("goto"));
}

#[test]
fn operator_pending_lists_motions_and_objects() {
    let mut h = Harness::with_size("|a b\n", 80, 30);
    h.keys("d");
    h.tick(300);
    let screen = h.screen();
    assert!(screen.contains("Next word start"), "{screen}");
    assert!(screen.contains("+inner"), "{screen}");
    h.keys("w");
    assert_eq!(h.text(), "b\n");
}

#[test]
fn registers_popup_shows_contents() {
    let mut h = Harness::with_size("|foo bar\n", 60, 16);
    h.keys("\"ayiw\"");
    h.tick(300);
    let screen = h.screen();
    assert!(screen.contains("registers"), "{screen}");
    assert!(screen.contains("\"a") && screen.contains("foo"), "{screen}");
}

#[test]
fn window_group_has_a_label() {
    let mut h = Harness::with_size("|a\n", 80, 30);
    h.keys("<C-w>");
    h.tick(300);
    assert!(h.screen().contains("window"));
    assert!(h.screen().contains("Split the window"));
}

#[test]
fn which_key_screen() {
    let mut h = Harness::with_size("|line one\nline two\n", 60, 14);
    h.keys("z");
    h.tick(300);
    h.assert_screen("p2_which_key_z");
}

#[test]
fn surround_lists_only_around_and_inner() {
    let mut h = Harness::with_size("|a b\n", 80, 30);
    h.keys("s");
    h.tick(300);
    let screen = h.screen();
    assert!(screen.contains("surround"), "{screen}");
    assert!(screen.contains("+around"), "{screen}");
    assert!(screen.contains("+inner"), "{screen}");
    assert!(!screen.contains("Next word start"), "{screen}");
    assert!(!screen.contains("Search forward"), "{screen}");
    h.keys("a");
    h.tick(300);
    let screen = h.screen();
    assert!(screen.contains("around"), "{screen}");
    assert!(screen.contains("paragraph"), "{screen}");
    h.keys("w)");
    assert_eq!(h.text(), "(a) b\n");
}

#[test]
fn surround_screen() {
    let mut h = Harness::with_size("|line one\nline two\n", 60, 14);
    h.keys("s");
    h.tick(300);
    h.assert_screen("p3_which_key_surround");
}

#[test]
fn a_box_without_a_row_for_the_keys_keeps_its_border() {
    // The box has two rows above the status line: its two borders.
    let mut h = Harness::with_size("|hello\n", 40, 4);
    h.keys("g");
    h.tick(300);
    let screen = h.screen();
    let bottom = screen.lines().nth(1).expect("a row");
    let border = bottom.trim_start_matches(['~', ' ']);
    assert!(border.starts_with('╰'), "{screen}");
    assert!(
        border.chars().all(|c| "╰─╯".contains(c)),
        "keys on the border:\n{screen}"
    );
}
