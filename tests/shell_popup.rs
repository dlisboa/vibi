//! `:sh {cmd}`: run a command in the background and show its output in a
//! popup, in the middle of the screen or above the command line.

use vibi::config::options::ShellPopup;
use vibi::testing::harness::Harness;

/// The screen row (0-based) that holds `needle`.
fn row_of(h: &Harness, needle: &str) -> usize {
    h.screen()
        .lines()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("{needle:?} is not on the screen:\n{}", h.screen()))
}

#[test]
fn sh_shows_the_output_in_a_popup() {
    let mut h = Harness::with_size("|a\n", 60, 20);
    h.keys(":sh echo hello<CR>");
    assert!(h.app.layers.has("shell-output"));
    assert!(h.screen().contains("hello"), "{}", h.screen());
    assert_eq!(h.text(), "a\n", "the buffer does not change");
}

#[test]
fn sh_shows_stderr_after_stdout_in_one_stream() {
    let mut h = Harness::with_size("|a\n", 60, 20);
    h.keys(":sh echo out; echo err >&2<CR>");
    let screen = h.screen();
    assert!(screen.contains("out") && screen.contains("err"), "{screen}");
}

#[test]
fn the_title_shows_the_exit_status_and_the_command() {
    let mut h = Harness::with_size("|a\n", 60, 20);
    h.keys(":sh exit 3<CR>");
    assert!(h.screen().contains("exit 3 · exit 3"), "{}", h.screen());
    h.keys("<Esc>:sh true<CR>");
    assert!(h.screen().contains("exit 0"), "{}", h.screen());
}

#[test]
fn the_popup_shows_running_while_the_command_runs() {
    let mut h = Harness::with_size("|a\n", 60, 20);
    h.keys_nowait(":sh sleep 30<CR>");
    assert!(h.screen().contains("running"), "{}", h.screen());
    h.keys_nowait("<Esc>");
    assert!(!h.app.layers.has("shell-output"), "Esc closes and kills");
}

#[test]
fn esc_q_and_enter_close_the_popup() {
    for key in ["<Esc>", "q", "<CR>"] {
        let mut h = Harness::with_size("|a\n", 60, 20);
        h.keys(":sh echo hi<CR>");
        h.keys(key);
        assert!(!h.app.layers.has("shell-output"), "{key} closes");
        assert!(!h.screen().contains("hi\n"), "{key}");
    }
}

#[test]
fn other_keys_do_not_reach_the_editor_while_the_popup_is_open() {
    let mut h = Harness::with_size("|a\n", 60, 20);
    h.keys(":sh echo hi<CR>");
    h.keys("x");
    assert_eq!(h.text(), "a\n");
    assert!(h.app.layers.has("shell-output"));
}

#[test]
fn a_new_sh_replaces_the_popup() {
    let mut h = Harness::with_size("|a\n", 60, 20);
    h.keys(":sh echo first<CR>");
    h.keys("<Esc>:sh echo second<CR>");
    let screen = h.screen();
    assert!(
        screen.contains("second") && !screen.contains("first"),
        "{screen}"
    );
}

#[test]
fn the_popup_is_in_the_middle_by_default() {
    let mut h = Harness::with_size("|a\n", 60, 20);
    h.keys(":sh echo hello<CR>");
    let row = row_of(&h, "│ hello");
    assert!((6..=13).contains(&row), "row {row}:\n{}", h.screen());
}

#[test]
fn the_popup_can_sit_above_the_command_line() {
    let mut h = Harness::with_size("|a\n", 60, 20);
    h.app.editor.config.options.shell_popup = ShellPopup::AboveCmdline;
    h.keys(":sh echo hello<CR>");
    // The command line is row 19, the status line row 18, the bottom
    // border of the popup row 17, and the output the row above it.
    assert_eq!(row_of(&h, "│ hello"), 16, "{}", h.screen());
}

#[test]
fn the_popup_keeps_its_share_of_a_very_wide_screen() {
    // 7300 * 9 does not fit in a `u16`.
    let mut h = Harness::with_size("|a\n", 7300, 20);
    h.keys(":sh yes x | head -8000 | tr -d '\\n'<CR>");
    let screen = h.screen();
    let top = screen.lines().find(|l| l.contains('╭')).expect("a box");
    assert_eq!(top.trim_start_matches(['~', ' ']).chars().count(), 6570);
}

#[test]
fn a_popup_without_a_row_for_the_output_keeps_its_border() {
    let mut h = Harness::with_size("|a\n", 40, 3);
    h.keys(":sh seq 1 9<CR>");
    // The box has two rows: the top border and the bottom border.
    for keys in ["", "k", "<C-u>", "g", "<C-d>", "g"] {
        h.keys(keys);
        let screen = h.screen();
        let last = screen.lines().last().expect("a row");
        assert!(last.contains("╰──"), "after {keys:?}:\n{screen}");
        assert!(!last.contains(['1', '9']), "after {keys:?}:\n{screen}");
    }
    // The scroll position is valid when the screen becomes higher.
    h.app.backend_mut().resize(40, 8);
    h.keys("");
    assert_eq!(row_of(&h, "│ 1 "), row_of(&h, "exit 0") + 1);
    h.keys("G");
    assert!(h.screen().contains("│ 9 "), "{}", h.screen());
}

#[test]
fn a_long_output_follows_the_end_and_scrolls() {
    let mut h = Harness::with_size("|a\n", 60, 20);
    h.keys(":sh seq 1 100<CR>");
    assert!(h.screen().contains("100"), "{}", h.screen());
    assert!(!h.screen().contains("│ 1 "), "the start is out of view");
    h.keys("g");
    assert!(
        h.screen().lines().any(|l| l.contains("│ 1 ")),
        "{}",
        h.screen()
    );
    h.keys("G");
    assert!(h.screen().contains("100"), "{}", h.screen());
    h.keys("k");
    assert!(!h.screen().contains("│ 100 "), "{}", h.screen());
}

#[test]
fn percent_is_the_current_file_and_the_command_runs_in_its_root() {
    let (mut h, _dir) = open_file("sh_popup");
    h.keys(":sh cat %; basename \"$PWD\"<CR>");
    let screen = h.screen();
    assert!(screen.contains("│ x "), "the text of the file:\n{screen}");
    assert!(
        screen.contains("│ sh_popup "),
        "the directory is the project root:\n{screen}"
    );
}

#[test]
fn sh_needs_a_command() {
    let mut h = Harness::with_size("|a\n", 60, 20);
    h.keys(":sh<CR>");
    assert!(
        h.message().is_some_and(|m| m.contains("E471")),
        "{:?}",
        h.message()
    );
    assert!(!h.app.layers.has("shell-output"));
}

#[test]
fn shell_is_not_a_command_any_more() {
    let mut h = Harness::with_size("|a\n", 60, 20);
    h.keys(":shell<CR>");
    assert!(
        h.message().is_some_and(|m| m.contains("E492")),
        "{:?}",
        h.message()
    );
}

#[test]
fn a_command_that_does_not_exist_shows_the_shell_error() {
    let mut h = Harness::with_size("|a\n", 60, 20);
    h.keys(":sh vibi-no-such-command<CR>");
    assert!(h.screen().contains("exit 127"), "{}", h.screen());
}

#[test]
fn output_over_the_line_limit_is_cut_and_the_command_stops() {
    let mut h = Harness::with_size("|a\n", 60, 20);
    h.keys(":sh yes<CR>");
    assert!(h.screen().contains("truncated"), "{}", h.screen());
}

/// A project directory `target/test-tmp/{name}` with `my file.txt`, which
/// the harness has open. The popup cuts a line that is wider than the
/// screen, and the checkout can have a path of any length. So do not look
/// for the full path of the directory on the screen.
fn open_file(name: &str) -> (Harness, std::path::PathBuf) {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".git")).expect("create dir");
    std::fs::write(dir.join("my file.txt"), "x\n").expect("write");
    let mut h = Harness::with_size("", 60, 20);
    h.keys(&format!(":e {}<CR>", dir.join("my file.txt").display()));
    (h, dir)
}

#[test]
fn name_variables_expand_to_the_parts_of_the_path() {
    let (mut h, dir) = open_file("sh_vars_parts");
    h.keys(":sh echo {filename} : {filedir} : {filepath} > parts.txt<CR>");
    let parts = std::fs::read_to_string(dir.join("parts.txt")).expect("the command wrote it");
    let file = dir.join("my file.txt");
    assert_eq!(
        parts,
        format!("my file.txt : {} : {}\n", dir.display(), file.display())
    );
}

#[test]
fn variables_work_inside_command_substitution() {
    let (mut h, dir) = open_file("sh_vars_cp");
    h.keys(":sh cp {filepath} {filedir}/$(basename {filedir})-foobar-{filename}<CR>");
    assert!(h.screen().contains("exit 0"), "{}", h.screen());
    assert!(dir.join("sh_vars_cp-foobar-my file.txt").exists());
}

#[test]
fn a_backslash_keeps_a_variable_literal() {
    let (mut h, _dir) = open_file("sh_vars_escape");
    h.keys(":sh echo \\{filename} \\%<CR>");
    assert!(h.screen().contains("│ {filename} %"), "{}", h.screen());
}

#[test]
fn braces_that_are_not_a_variable_stay() {
    let (mut h, _dir) = open_file("sh_vars_braces");
    h.keys(":sh echo {a,b} ${HOME:+yes} {filenam}<CR>");
    assert!(h.screen().contains("│ a b yes {filenam}"), "{}", h.screen());
}

#[test]
fn a_file_variable_without_a_file_is_an_error() {
    let mut h = Harness::with_size("|a\n", 60, 20);
    h.keys(":sh echo {filename}<CR>");
    assert!(
        h.message().is_some_and(|m| m.contains("E499")),
        "{:?}",
        h.message()
    );
    assert!(!h.app.layers.has("shell-output"));
    h.keys(":!echo {filedir}<CR>");
    assert!(
        h.message().is_some_and(|m| m.contains("E499")),
        "{:?}",
        h.message()
    );
}
