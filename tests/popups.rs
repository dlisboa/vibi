//! Popups, which-key, reusable `Menu<T>` and cmdline completion.

use vibi::config::themes;
use vibi::core::rect::Rect;
use vibi::testing::harness::Harness;
use vibi::ui::menu::{Line, Menu, MenuItem};
use vibi::ui::popup::{Anchor, draw_box, place};
use vibi::ui::surface::Surface;

#[derive(Debug)]
struct Item {
    name: &'static str,
    doc: Option<&'static str>,
}

impl MenuItem for Item {
    fn label(&self) -> Line {
        Line::plain(self.name)
    }

    fn doc(&self) -> Option<String> {
        self.doc.map(str::to_string)
    }
}

#[test]
fn popup_flips_above_at_bottom() {
    let screen = Rect::new(0, 0, 80, 20);
    let below = place(Anchor::Cursor(10, 4), 20, 6, screen);
    assert_eq!(below.y, 5, "fits below cursor row 4");
    assert_eq!(below.bottom(), 11);

    let above = place(Anchor::Cursor(10, 15), 20, 6, screen);
    assert!(above.bottom() <= 15, "flips above row 15: {above:?}");
    assert!(above.y >= screen.y);
    assert!(above.bottom() <= screen.h - 2, "never covers status line");
}

#[test]
fn popup_clamps_in_tiny_terminal() {
    for (w, h) in [(10, 4), (6, 3), (2, 2), (1, 1), (0, 0)] {
        let screen = Rect::new(0, 0, w, h);
        for anchor in [
            Anchor::BottomRight,
            Anchor::AboveCmdline,
            Anchor::Center,
            Anchor::Cursor(50, 50),
            Anchor::Cursor(0, 0),
        ] {
            let r = place(anchor, 40, 15, screen);
            assert!(r.right() <= screen.right(), "{anchor:?} in {w}x{h}: {r:?}");
            assert!(
                r.bottom() <= screen.bottom(),
                "{anchor:?} in {w}x{h}: {r:?}"
            );
            let mut s = Surface::new(screen);
            let theme = themes::dark();
            draw_box(&mut s, r, "title", theme.popup_border, theme.popup);
        }
    }
}

#[test]
fn which_key_stays_above_status_line_and_sorts() {
    let mut h = Harness::with_size("|hello\nworld\n", 72, 16);
    h.keys("g");
    h.tick(300);
    let screen = h.screen();
    let lines: Vec<&str> = screen.lines().collect();
    let status = lines[14];
    assert!(
        status.contains("NOR") && status.contains("1:1"),
        "status line must stay uncovered: {status:?}"
    );
    assert!(screen.contains("goto"), "{screen}");
}

#[test]
fn menu_scrolls_draws_scrollbar_and_doc_panel() {
    let items: Vec<Item> = (0..10)
        .map(|i| Item {
            name: match i {
                0 => "alpha",
                1 => "beta",
                2 => "gamma",
                3 => "delta",
                4 => "epsilon",
                5 => "zeta",
                6 => "eta",
                7 => "theta",
                8 => "iota",
                _ => "kappa",
            },
            doc: Some("Documentation for the selected item"),
        })
        .collect();
    let mut menu = Menu::new(items).with_max_rows(4);
    menu.set_selected(6);
    let screen = Rect::new(0, 0, 72, 16);
    let mut surface = Surface::new(screen);
    let theme = themes::dark();
    menu.render(Anchor::AboveCmdline, screen, &mut surface, &theme);
    let text = surface.to_text();
    assert!(text.contains("eta"), "scrolled to selected item:\n{text}");
    assert!(text.contains('▐'), "scrollbar shown:\n{text}");
    assert!(
        text.contains("Documentation for"),
        "doc side panel shown:\n{text}"
    );
}

#[test]
fn p3_which_key_snapshot() {
    let mut h = Harness::with_size("|fn main() {\n    let x = 1;\n}\n", 72, 16);
    h.keys("g");
    h.tick(300);
    h.assert_screen("p3_which_key");
}

#[test]
fn p3_cmdline_completion_snapshot() {
    let mut h = Harness::with_size("|fn main() {\n    let x = 1;\n}\n", 72, 16);
    h.keys(":wr<Tab>");
    h.assert_screen("p3_cmdline_completion");
}
