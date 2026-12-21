//! The completion grid of the command line: `:l<Tab>` shows the commands
//! that start with `l` in a grid, as the prompt of Helix does.

use std::fs;
use std::path::PathBuf;

use vibi::testing::harness::Harness;
use vibi::ui::style::{Modifiers, Style};

fn harness() -> Harness {
    Harness::with_size("|a\n", 72, 16)
}

fn line(h: &Harness) -> String {
    h.app.editor.cmdline.text.clone()
}

/// The rows of the grid box, without the border: from the top border to
/// the bottom border.
fn grid_rows(h: &Harness) -> Vec<String> {
    let screen = h.screen();
    let lines: Vec<&str> = screen.lines().collect();
    let top = lines
        .iter()
        .position(|l| l.contains("╭─"))
        .expect("a grid box");
    let bottom = lines
        .iter()
        .position(|l| l.contains("╰──"))
        .expect("the box has a bottom");
    lines[top..=bottom]
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// The style of the first cell of `needle` in the grid box.
fn style_of(h: &Harness, needle: &str) -> Style {
    let screen = h.screen();
    let (y, row) = screen
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains("│") && l.contains(needle))
        .unwrap_or_else(|| panic!("{needle} is in the grid:\n{screen}"));
    let x = row[..row.find(needle).expect("found")].chars().count();
    let cell = h
        .app
        .backend()
        .screen
        .get(u16::try_from(x).expect("x"), u16::try_from(y).expect("y"));
    cell.expect("a cell").style
}

#[test]
fn l_tab_shows_all_commands_that_start_with_l_in_a_grid() {
    let mut h = harness();
    h.keys(":l<Tab>");
    let rows = grid_rows(&h);
    let all = rows.join("\n");
    for name in ["ls", "lsp-log", "lsp-restart", "lsp-start", "lsp-stop"] {
        assert!(all.contains(name), "{name} is in the grid:\n{all}");
    }
    assert!(
        !all.contains("write") && !all.contains("quit"),
        "only the l commands:\n{all}"
    );
    assert!(rows[0].contains("commands 1/5"), "{}", rows[0]);
    assert!(
        rows[1].contains("ls") && rows[1].contains("lsp-stop"),
        "one row of cells: {}",
        rows[1]
    );
    assert!(
        rows[2].contains("List the buffers"),
        "the doc of the selected match: {}",
        rows[2]
    );
    assert_eq!(line(&h), "ls", "the first match is in the line");
}

#[test]
fn tab_moves_the_selection_and_the_doc() {
    let mut h = harness();
    h.keys(":l<Tab><Tab>");
    assert_eq!(line(&h), "lsp-log");
    assert!(
        grid_rows(&h)[2].contains("Open the log (stderr)"),
        "{:?}",
        grid_rows(&h)
    );
    h.keys("<S-Tab>");
    assert_eq!(line(&h), "ls");
    h.keys("<S-Tab>");
    assert_eq!(line(&h), "lsp-stop", "S-Tab wraps");
}

#[test]
fn the_selected_cell_has_the_selection_style_and_the_typed_part_is_bold() {
    let mut h = harness();
    h.keys(":l<Tab><Tab>");
    let theme = h.app.editor.config.theme.clone();
    let selected = style_of(&h, "lsp-log");
    assert_eq!(selected.bg, theme.popup_selected.bg);
    assert!(selected.bg.is_some() && selected.bg != theme.popup.bg);
    let other = style_of(&h, "lsp-stop");
    assert_eq!(
        other.bg, theme.popup.bg,
        "the other cells have the popup style"
    );
    assert!(
        selected.mods.contains(Modifiers::BOLD),
        "the typed `l` is bold"
    );
    let rest = style_of(&h, "sp-stop");
    assert!(!rest.mods.contains(Modifiers::BOLD), "the rest is not");
}

#[test]
fn the_cells_fill_the_columns_from_the_top() {
    let mut h = harness();
    h.keys(":<Tab>");
    let rows = grid_rows(&h);
    // Eight rows: the first column goes down, then the second.
    assert!(
        rows[1].contains("args") && rows[1].contains("buffer-list"),
        "{}",
        rows[1]
    );
    assert!(
        rows[2].contains("balt") && rows[2].contains("buffer-next"),
        "{}",
        rows[2]
    );
    assert!(rows[8].contains("buffer-close"), "{}", rows[8]);
    assert!(rows[0].contains("commands 1/101 · page 1/4"), "{}", rows[0]);
}

#[test]
fn arrows_move_in_the_grid() {
    let mut h = harness();
    h.keys(":<Tab>");
    assert_eq!(line(&h), "args");
    h.keys("<Down>");
    assert_eq!(line(&h), "balt");
    h.keys("<Up><Up>");
    assert_ne!(line(&h), "args", "Up from the first wraps to the last");
    h.keys("<Tab>");
    assert_eq!(line(&h), "args");
    h.keys("<Right>");
    assert_eq!(line(&h), "buffer-list", "the same row, the next column");
    h.keys("<Right><Left>");
    assert_eq!(line(&h), "buffer-list");
    h.keys("<Left><Left>");
    assert_eq!(line(&h), "args", "the first column stays");
}

#[test]
fn the_grid_has_pages() {
    let mut h = harness();
    h.keys(":<Tab>");
    for _ in 0..4 {
        h.keys("<Right>");
    }
    let rows = grid_rows(&h);
    assert!(rows[0].contains("page 2/4"), "{}", rows[0]);
    assert!(!rows.join("\n").contains("balt"), "the first page is gone");
    h.keys("<Left><Left><Left><Left>");
    assert!(grid_rows(&h)[0].contains("page 1/4"));
}

#[test]
fn typing_or_esc_closes_the_grid_and_up_is_history_again() {
    let mut h = harness();
    h.keys(":2<CR>:l<Tab>");
    assert!(h.screen().contains("╭─"));
    h.keys("s");
    assert!(!h.screen().contains("╭─"), "a typed key closes the grid");
    h.keys("<Esc>:l<Tab><Esc>");
    assert!(!h.screen().contains("╭─"));
    h.keys(":<Up>");
    assert_eq!(line(&h), "2", "without a grid, Up browses the history");
}

#[test]
fn capital_aliases_only_for_a_capital() {
    let mut h = harness();
    h.keys(":fi<Tab>");
    assert!(!grid_rows(&h).join("\n").contains("Files"));
    let mut h = harness();
    h.keys(":Fi<Tab>");
    assert_eq!(line(&h), "Files");
}

#[test]
fn files_and_options_have_their_own_title() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-tmp/cmdline-grid");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("a directory");
    for name in ["alpha.txt", "alpine.txt", "beta.txt"] {
        fs::write(dir.join(name), "x\n").expect("write");
    }
    let mut h = harness();
    h.keys(&format!(":e {}/al<Tab>", dir.display()));
    let rows = grid_rows(&h);
    assert!(rows[0].contains("files 1/2"), "{}", rows[0]);
    assert_eq!(rows.len(), 3, "no doc row for files: {rows:?}");
    let mut h = harness();
    h.keys(":set tab<Tab>");
    let rows = grid_rows(&h);
    assert!(rows[0].contains("options 1/1"), "{}", rows[0]);
    assert!(rows.join("\n").contains("The width of a tab stop"));
}

#[test]
fn a_small_screen_and_long_labels_do_not_break() {
    let mut h = Harness::with_size("|a\n", 20, 8);
    h.keys(":<Tab>");
    let rows = grid_rows(&h);
    assert!(rows.iter().all(|r| r.chars().count() <= 20), "{rows:?}");
    assert!(rows[0].contains("commands 1/"));
    let mut h = Harness::with_size("|a\n", 12, 6);
    h.keys(":<Tab><Right><Down>");
    assert!(h.screen().contains("╭"), "{}", h.screen());
}

#[test]
fn one_match_shows_a_box_with_its_doc() {
    let mut h = harness();
    h.keys(":nohl<Tab>");
    let rows = grid_rows(&h);
    assert!(rows[0].contains("commands 1/1"), "{}", rows[0]);
    assert!(rows[1].contains("nohlsearch"));
    assert!(rows[2].contains("Hide the search highlight"));
}

#[test]
fn the_grid_snapshot() {
    let mut h = harness();
    h.keys(":l<Tab><Tab>");
    h.assert_screen("p3_cmdline_grid");
    let mut h = harness();
    h.keys(":<Tab>");
    h.assert_screen("p3_cmdline_grid_all");
}
