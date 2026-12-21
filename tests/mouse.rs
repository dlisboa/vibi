//! The mouse: click, drag and wheel.

use vibi::editor::mode::Mode;
use vibi::editor::view::View;
use vibi::event::Event;
use vibi::input::mouse::{MouseEvent, MouseKind};
use vibi::testing::harness::Harness;

fn gutter(h: &Harness) -> u16 {
    let (_, doc) = h.app.editor.current();
    View::gutter_width_for(doc, &h.app.editor.config.options)
}

/// Send a mouse event at text column `col` and screen row `row`.
fn mouse(h: &mut Harness, kind: MouseKind, col: u16, row: u16) {
    let x = gutter(h) + col;
    h.app
        .handle_event(Event::Mouse(MouseEvent { kind, x, y: row }));
    h.app.render().expect("render");
}

fn pos(h: &Harness) -> usize {
    h.app.editor.current().0.cursors.primary().pos
}

fn harness(markup: &str) -> Harness {
    let mut h = Harness::with_size(markup, 40, 8);
    h.app.render().expect("render");
    h
}

#[test]
fn click_moves_the_cursor() {
    let mut h = harness("|alpha\nbeta\ngamma\n");
    mouse(&mut h, MouseKind::Down, 2, 2);
    assert_eq!(pos(&h), 6 + 5 + 2, "line 3, column 2");
}

#[test]
fn click_past_the_line_end_goes_to_the_last_char() {
    let mut h = harness("|alpha\nbeta\n");
    mouse(&mut h, MouseKind::Down, 30, 1);
    assert_eq!(pos(&h), 6 + 3);
}

#[test]
fn click_below_the_text_goes_to_the_last_line() {
    let mut h = harness("|alpha\nbeta\n");
    mouse(&mut h, MouseKind::Down, 1, 4);
    assert_eq!(pos(&h), 6 + 1);
}

#[test]
fn click_in_the_gutter_keeps_the_cursor() {
    let mut h = harness("|alpha\nbeta\n");
    h.app.handle_event(Event::Mouse(MouseEvent {
        kind: MouseKind::Down,
        x: 0,
        y: 1,
    }));
    assert_eq!(pos(&h), 0);
}

#[test]
fn click_in_insert_mode_can_reach_the_line_end() {
    let mut h = harness("|alpha\nbeta\n");
    h.keys("i");
    mouse(&mut h, MouseKind::Down, 30, 0);
    assert_eq!(h.mode(), Mode::Insert);
    assert_eq!(pos(&h), 5);
}

#[test]
fn drag_selects_and_click_ends_visual_mode() {
    let mut h = harness("|alpha beta\n");
    mouse(&mut h, MouseKind::Down, 1, 0);
    mouse(&mut h, MouseKind::Drag, 4, 0);
    mouse(&mut h, MouseKind::Up, 4, 0);
    assert!(matches!(h.mode(), Mode::Visual(_)));
    let cursor = *h.app.editor.current().0.cursors.primary();
    assert_eq!((cursor.anchor, cursor.pos), (Some(1), 4));
    mouse(&mut h, MouseKind::Down, 7, 0);
    assert_eq!(h.mode(), Mode::Normal);
    assert_eq!(pos(&h), 7);
}

#[test]
fn wheel_scrolls_without_moving_off_screen() {
    let text = "line\n".repeat(50);
    let mut h = harness(&format!("|{text}"));
    mouse(&mut h, MouseKind::ScrollDown, 2, 2);
    let (view, doc) = h.app.editor.current();
    assert_eq!(view.top_line, 3);
    let line = doc.text.char_to_line(view.cursors.primary().pos);
    assert!(line >= 3, "the cursor stays in view: line {line}");
    mouse(&mut h, MouseKind::ScrollUp, 2, 2);
    assert_eq!(h.app.editor.current().0.top_line, 0);
}

#[test]
fn click_in_a_wrapped_line() {
    let mut h = Harness::with_size("|alpha beta gamma delta epsilon zeta\nsecond\n", 24, 8);
    h.app.editor.config.options.soft_wrap = true;
    h.app.render().expect("render");
    // Row 0: "alpha beta gamma " (chars 0..17).
    // Row 1: "↪ delta epsilon zeta" ("↪ " takes cols 0..2, 'd' is at col 2, 'e' at col 3).
    mouse(&mut h, MouseKind::Down, 3, 1);
    assert_eq!(pos(&h), 18, "second screen row after wrap indicator");
    // Clicking on the wrap indicator clamps to the first char of that row ('d').
    mouse(&mut h, MouseKind::Down, 0, 1);
    assert_eq!(pos(&h), 17, "wrap indicator clamps to row start");

    // With column wrapping (no linebreak or indicator), row 1 starts at body width.
    let opts = &mut h.app.editor.config.options;
    opts.linebreak = false;
    opts.breakindent = false;
    opts.wrap_indicator = None;
    h.app.render().expect("render");
    let width = 24 - gutter(&h);
    mouse(&mut h, MouseKind::Down, 3, 1);
    assert_eq!(pos(&h), usize::from(width) + 3, "column-wrapped second row");
}

#[test]
fn the_option_turns_the_mouse_off() {
    let mut h = harness("|alpha\nbeta\n");
    h.app.editor.config.options.mouse = false;
    mouse(&mut h, MouseKind::Down, 2, 1);
    assert_eq!(pos(&h), 0);
}
