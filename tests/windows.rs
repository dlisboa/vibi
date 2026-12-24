//! Windows: :sp, :vsp, <C-w> commands, and several views of one document.

use vibi::core::rect::Rect;
use vibi::testing::harness::Harness;

fn areas(h: &Harness) -> Vec<Rect> {
    let editor = &h.app.editor;
    editor
        .layout
        .views()
        .iter()
        .map(|id| editor.views[id].area)
        .collect()
}

fn focus_area(h: &Harness) -> Rect {
    h.app.editor.current().0.area
}

#[test]
fn sp_then_vsp_areas() {
    let mut h = Harness::new("|a\nb\n");
    h.keys(":sp<CR>:vsp<CR>");
    assert_eq!(
        areas(&h),
        vec![
            Rect::new(0, 0, 80, 11),
            Rect::new(0, 11, 39, 12),
            Rect::new(40, 11, 40, 12)
        ]
    );
    assert_eq!(
        focus_area(&h),
        Rect::new(40, 11, 40, 12),
        "the new window has the focus"
    );
    assert!(
        h.screen().lines().nth(11).is_some_and(|l| l.contains('│')),
        "a separator between the side-by-side windows"
    );
}

#[test]
fn close_last_window_quits() {
    let mut h = Harness::new("|a\n");
    h.keys("<C-w>q");
    assert!(h.app.editor.should_quit);
}

#[test]
fn q_in_split_closes_window_only() {
    let mut h = Harness::new("|a\n");
    h.keys("x:sp<CR>:q<CR>");
    assert!(!h.app.editor.should_quit);
    assert_eq!(h.app.editor.views.len(), 1);
    assert_eq!(focus_area(&h), Rect::new(0, 0, 80, 23));
}

#[test]
fn ctrl_w_hjkl_geometric() {
    let mut h = Harness::new("|a\n");
    h.keys(":sp<CR>:vsp<CR>");
    let bottom_right = h.app.editor.focus;
    h.keys("<C-w>h");
    assert_eq!(focus_area(&h).x, 0);
    assert_eq!(focus_area(&h).y, 11);
    h.keys("<C-w>l");
    assert_eq!(h.app.editor.focus, bottom_right);
    h.keys("<C-w>k");
    assert_eq!(focus_area(&h).y, 0);
    h.keys("<C-w>j");
    assert_eq!(
        (focus_area(&h).x, focus_area(&h).y),
        (0, 11),
        "down from the top goes to the window under the cursor column"
    );
    h.keys("<C-w><C-l><C-w>h");
    assert_eq!(focus_area(&h).x, 0);
    h.keys("<C-w>l<C-w>w<C-w>w<C-w>w");
    assert_eq!(
        h.app.editor.focus, bottom_right,
        "w cycles through all windows"
    );
}

#[test]
fn equalize_and_resize() {
    let mut h = Harness::new("|a\n");
    h.keys(":sp<CR>5<C-w>+");
    assert_eq!(focus_area(&h).h, 17);
    h.keys("<C-w>=");
    assert_eq!(focus_area(&h).h, 12);
    h.keys("99<C-w>-");
    assert_eq!(
        focus_area(&h).h,
        2,
        "a window keeps one text row and its status line"
    );
    h.keys("<C-w>_");
    assert_eq!(focus_area(&h).h, 21);
    h.keys(":vsp<CR>10<C-w><lt>");
    assert_eq!(focus_area(&h).w, 30);
    h.keys("<C-w><bar>");
    assert_eq!(focus_area(&h).w, 78);
}

#[test]
fn only_and_close() {
    let mut h = Harness::new("|a\n");
    h.keys(":sp<CR>:vsp<CR>:only<CR>");
    assert_eq!(h.app.editor.views.len(), 1);
    h.keys(":sp<CR><C-w>c");
    assert_eq!(h.app.editor.views.len(), 1);
}

#[test]
fn move_window_to_edge() {
    let mut h = Harness::new("|a\n");
    h.keys(":vsp<CR><C-w>J");
    assert_eq!(focus_area(&h), Rect::new(0, 11, 80, 12));
}

#[test]
fn same_doc_two_views_independent_cursors() {
    let mut h = Harness::new("|a\nb\nc\n");
    h.keys(":sp<CR>G<C-w>k");
    assert_eq!(h.markup(), "|a\nb\nc\n");
    h.keys("<C-w>j");
    assert_eq!(h.markup(), "a\nb\n|c\n");
}

#[test]
fn edit_in_one_view_maps_other_views_cursor() {
    let mut h = Harness::new("a\nb\n|c\n");
    h.keys(":sp<CR>ggOnew<Esc><C-w>k");
    assert_eq!(h.markup(), "new\na\nb\n|c\n");
    h.keys("<C-w>juu<C-w>k");
    assert_eq!(h.markup(), "a\nb\n|c\n", "undo in one view maps the other");
}

#[test]
fn new_and_vnew_open_empty_buffers() {
    let mut h = Harness::new("|a\n");
    h.keys(":new<CR>");
    assert_eq!(h.text(), "");
    assert_eq!(h.app.editor.views.len(), 2);
    h.keys(":vnew<CR>");
    assert_eq!(h.app.editor.views.len(), 3);
}

#[test]
fn split_with_file() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-tmp/windows");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("other.txt");
    std::fs::write(&path, "other\n").expect("write");
    let mut h = Harness::new("|a\n");
    h.keys(&format!(":vsplit {}<CR>", path.display()));
    assert_eq!(h.text(), "other\n");
    h.keys("<C-w>h");
    assert_eq!(h.text(), "a\n");
}

#[test]
fn tiny_terminal_with_splits_no_panic() {
    let mut h = Harness::with_size("|a\nb\n", 6, 4);
    h.keys(":sp<CR>:sp<CR>:vsp<CR>:vsp<CR>:vsp<CR><C-w>j<C-w>l");
    for (w, height) in [(1, 1), (0, 0), (3, 2)] {
        h.app.backend_mut().resize(w, height);
        h.keys("");
    }
}

#[test]
fn splits_screen() {
    let mut h = Harness::with_size("|one\ntwo\n", 40, 10);
    h.keys(":sp<CR>:vsp<CR>j");
    h.assert_screen("p2_splits");
}

#[test]
fn headless_lays_out_before_the_keys() {
    let editor = vibi::editor::Editor::new(vibi::config::Config::default());
    let app = vibi::app::run_headless(editor, (80, 24), ":sp<CR><C-w>_").expect("valid keys");
    assert_eq!(app.editor.current().0.area.h, 21);
}

#[test]
fn splits_go_below_and_right() {
    let mut h = Harness::new("|a\n");
    h.keys(":sp<CR>");
    assert_eq!(focus_area(&h).y, 11, "the new window is below");
    h.keys(":vsp<CR>");
    assert_eq!(focus_area(&h).x, 40, "the new window is on the right");
    h.keys(":new<CR>");
    assert!(focus_area(&h).y > 11, "`:new` is below too");
}

#[test]
fn ctrl_w_x_exchanges_with_the_last_window() {
    let mut h = Harness::new("|a\n");
    h.keys(":vsp<CR>ib<Esc>");
    let right = h.app.editor.focus;
    h.keys("<C-w>h");
    let left = h.app.editor.focus;
    assert_eq!(focus_area(&h).x, 0);
    // The last window is `right`. Exchange: it goes to the left.
    h.keys("<C-w>x");
    let views = h.app.editor.layout.views();
    assert_eq!(views, vec![right, left], "the two windows swapped places");
    assert_eq!(h.app.editor.focus, right, "the cursor stays at the left");
    assert_eq!(focus_area(&h).x, 0);
    h.keys("<C-w>x");
    assert_eq!(h.app.editor.layout.views(), vec![left, right], "and back");
}

#[test]
fn ctrl_w_x_without_a_last_window_does_nothing() {
    let mut h = Harness::new("|a\n");
    h.keys("<C-w>x");
    assert_eq!(h.app.editor.views.len(), 1);
}

#[test]
fn windows_without_the_focus_keep_their_syntax_colors() {
    let mut h = Harness::new("|fn main() {}\n");
    h.app.editor.current_mut().1.set_language(Some("rust"));
    h.keys(":sp<CR><C-w>k");
    h.app.render().expect("render");
    let dim = h.app.editor.config.theme.text_inactive;
    let screen = &h.app.backend().screen;
    for y in 0..24 {
        for x in 0..80 {
            let style = screen.get(x, y).map(|c| c.style);
            assert_ne!(style, Some(dim), "no cell is dimmed ({x},{y})");
        }
    }
}

/// A wide window at the left with a line of 400 cells and then `second`,
/// and two windows at the right of it. The focus is on the left window.
fn wrapped_beside_two(text: &str) -> Harness {
    let mut h = Harness::new(text);
    h.keys(":set wrap<CR>:vs<CR>:sp<CR><C-w>h");
    assert_eq!(focus_area(&h).x, 0);
    h
}

#[test]
fn a_wrapped_cursor_goes_to_the_window_on_its_screen_row() {
    let text = format!("|{}\nsecond\n", "long ".repeat(80));
    let upper = |keys: &str| {
        let mut h = wrapped_beside_two(&text);
        h.keys(keys).keys("<C-w>l");
        focus_area(&h).y == 0
    };
    assert!(upper(""), "the first row of line 1");
    assert!(!upper("j"), "line 2 is on the 12th row or below");
    assert!(!upper("$"), "the last row of line 1");
}

#[test]
fn a_wrapped_cursor_goes_to_the_window_on_its_screen_column() {
    let text = format!("|{}\nsecond\n", "long ".repeat(80));
    let left = |keys: &str| {
        let mut h = Harness::new(&text);
        // Two windows at the top, and a wide window with the focus.
        h.keys(":set wrap<CR>:sp<CR><C-w>k:vs<CR><C-w>j").keys(keys);
        h.keys("<C-w>k");
        focus_area(&h).x == 0
    };
    assert!(left(""), "column 1");
    assert!(!left("60|"), "column 60 of the first row");
    assert!(left("90|"), "near the start of the second row");
    assert!(!left("140|"), "near the end of the second row");
}

#[test]
fn keys_see_the_new_layout_before_the_next_frame() {
    // `Harness::keys` draws one frame after all keys, as `--headless` does.
    let text = format!("|{}\nsecond\n", "long ".repeat(80));
    let mut h = Harness::new(&text);
    h.keys(":set wrap<CR>:vs<CR>:sp<CR><C-w>hj<C-w>l");
    assert_ne!(focus_area(&h).y, 0, "line 2 is on the 12th row or below");

    let mut h = Harness::new(&text);
    h.keys(":set wrap<CR>:vs<CR>gj");
    let pos = h.app.editor.current().0.cursors.primary().pos;
    assert_eq!(pos, 36, "the new window has 36 cells for the text");
}

#[test]
fn an_inlay_hint_moves_the_cursor_to_another_window() {
    use vibi::editor::lsp_state::InlayHint;
    let mut h = Harness::new("|abc\n");
    h.keys(":sp<CR><C-w>k:vs<CR><C-w>j");
    h.app.editor.config.options.inlay_hints = true;
    h.app.editor.current_mut().1.inlay_hints = vec![InlayHint {
        pos: 0,
        label: "x".repeat(50),
        kind: None,
        padding_left: false,
        padding_right: false,
    }];
    h.keys("<C-w>k");
    assert_ne!(focus_area(&h).x, 0, "the cursor is after 50 cells of hint");
}

#[test]
fn with_wrap_the_screen_follows_the_cursor_down() {
    let long = "x".repeat(100);
    let mut h = Harness::with_size(&format!("|{long}\n{long}\n{long}\nlast\n"), 30, 8);
    h.keys(":set wrap<CR>G");
    assert!(h.screen().contains("last"), "{}", h.screen());
    h.keys("gg");
    let top = h.screen().lines().next().unwrap_or("").to_string();
    assert!(top.contains('x'), "{}", h.screen());
}
