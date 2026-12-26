//! Fuzzy picker tests and snapshot (Task 3.6).

use std::borrow::Cow;
use std::path::PathBuf;
use std::time::Instant;

use vibi::editor::Editor;
use vibi::editor::lsp_state::{Diagnostic, Severity};
use vibi::testing::harness::Harness;
use vibi::ui::compositor::Component;
use vibi::ui::picker::{Open, Picker, PickerItem, PreviewTarget};

#[derive(Debug, Clone)]
struct TestItem {
    label: String,
    path: Option<PathBuf>,
}

impl PickerItem for TestItem {
    fn text(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.label)
    }

    fn preview(&self) -> Option<PreviewTarget> {
        self.path.as_ref().map(|p| PreviewTarget::File {
            path: p.clone(),
            line: 0,
        })
    }

    fn on_accept(&self, ed: &mut Editor, how: Open) {
        if let Some(path) = &self.path {
            let _ = match how {
                Open::Current => ed.open_path(path),
                Open::Split => {
                    ed.split(vibi::editor::layout::Dir::Horizontal, None);
                    ed.open_path(path)
                }
                Open::VSplit => {
                    ed.split(vibi::editor::layout::Dir::Vertical, None);
                    ed.open_path(path)
                }
            };
        } else {
            ed.set_info(format!("picked:{}:{how:?}", self.label));
        }
    }
}

#[test]
fn picker_filters_and_accepts() {
    let mut h = Harness::with_size("|a\n", 72, 18);
    let items = vec![
        TestItem {
            label: "src/main.rs".into(),
            path: None,
        },
        TestItem {
            label: "src/fuzzy.rs".into(),
            path: None,
        },
        TestItem {
            label: "docs/README.md".into(),
            path: None,
        },
    ];
    h.app.layers.push(Box::new(Picker::new("files", items)));
    h.keys("fuz<CR>");
    assert!(!h.app.layers.has("picker"));
    assert_eq!(h.message().as_deref(), Some("picked:src/fuzzy.rs:Current"));
}

/// The width of the box on the screen, in cells.
fn box_width(h: &Harness) -> usize {
    let screen = h.screen();
    let top = screen.lines().find_map(|line| line.split_once('╭'));
    let (between, _) = top.and_then(|t| t.1.rsplit_once('╮')).expect("a box");
    between.chars().count() + 2
}

#[test]
fn a_large_box_keeps_its_share_of_a_very_wide_screen() {
    // 772 * 85 does not fit in a `u16`.
    for (screen, width) in [(771, 655), (772, 656), (7300, 6205)] {
        let mut h = Harness::with_size("|a\n", screen, 24);
        let items = vec![TestItem {
            label: "src/main.rs".into(),
            path: None,
        }];
        h.app.layers.push(Box::new(Picker::new("files", items)));
        h.keys("m");
        assert_eq!(box_width(&h), width, "the picker on {screen} columns");
        h.keys("<Esc>x:undo<CR>");
        assert_eq!(box_width(&h), width, "the undo tree on {screen} columns");
    }
}

#[test]
fn picker_vsplit_open() {
    let mut h = Harness::with_size("|a\n", 72, 18);
    let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.rs");
    let items = vec![TestItem {
        label: "tests/fixtures/sample.rs".into(),
        path: Some(sample),
    }];
    h.app.layers.push(Box::new(Picker::new("files", items)));
    h.keys("<C-v>");
    assert!(!h.app.layers.has("picker"));
    assert_eq!(h.app.editor.views.len(), 2, "opened in a vertical split");
    assert_eq!(h.app.editor.current().1.display_name(), "sample.rs");
}

#[test]
fn picker_sources_buffers_diagnostics_commands_and_grep() {
    let mut h = Harness::with_size("|fn alpha() {}\nfn beta() {}\n", 72, 18);
    h.app.editor.current_mut().1.diagnostics.push(Diagnostic {
        range: (0, 2),
        severity: Severity::Error,
        message: "bad token".into(),
        source: None,
        code: None,
    });
    h.keys("<Space>d");
    assert!(h.app.layers.has("picker"), "diagnostics picker opens");
    assert!(h.screen().contains("bad token"));
    h.keys("<Esc>");
    assert!(!h.app.layers.has("picker"));

    h.keys("<Space>b");
    assert!(h.app.layers.has("picker"), "buffer picker opens");
    h.keys("<Esc>");

    h.keys(":grep word_counts<CR>");
    assert!(h.app.layers.has("picker"), ":grep opens picker");
    assert!(h.screen().contains("sample.rs"));
    h.keys("<Esc>");
}

#[test]
#[cfg_attr(debug_assertions, ignore = "timing check runs in release mode")]
fn picker_100k_items_under_16ms() {
    let items: Vec<TestItem> = (0..100_000)
        .map(|i| TestItem {
            label: format!("src/module_{}/component_{}.rs", i / 100, i % 100),
            path: None,
        })
        .collect();
    let mut picker = Picker::new("files", items);
    let mut editor = Editor::with_text(vibi::config::Config::default(), "a\n");
    for ch in "mod_42 comp".chars() {
        let key = vibi::input::key::KeyEvent::char(ch);
        picker.handle_key(key, &mut editor);
    }
    let start = Instant::now();
    picker.handle_key(vibi::input::key::KeyEvent::char('5'), &mut editor);
    let elapsed = start.elapsed();
    assert!(
        elapsed.as_millis() < 16,
        "100k incremental filter took {elapsed:?}"
    );
}

#[test]
fn p3_file_picker_snapshot() {
    let mut h = Harness::with_size("|fn main() {}\n", 76, 18);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let items = vec![
        TestItem {
            label: "tests/fixtures/sample.rs".into(),
            path: Some(root.join("tests/fixtures/sample.rs")),
        },
        TestItem {
            label: "tests/fixtures/hello.txt".into(),
            path: Some(root.join("tests/fixtures/hello.txt")),
        },
    ];
    h.app.layers.push(Box::new(Picker::new("files", items)));
    h.keys("sam");
    h.assert_screen("p3_file_picker");
}

/// A picker whose preview targets line 3 (0-based 2) of a fixture file.
#[derive(Debug, Clone)]
struct LocationItem {
    label: String,
    muted: usize,
}

impl PickerItem for LocationItem {
    fn text(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.label)
    }

    fn preview(&self) -> Option<PreviewTarget> {
        Some(PreviewTarget::File {
            path: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.rs"),
            line: 2,
        })
    }

    fn muted_len(&self) -> usize {
        self.muted
    }

    fn on_accept(&self, _: &mut Editor, _: Open) {}
}

/// The cell `(x, y)` where `text` starts on the screen.
fn find_text(h: &Harness, text: &str) -> (u16, u16) {
    let screen = &h.app.backend().screen;
    for y in 0..24 {
        let row: String = (0..100)
            .map(|x| screen.get(x, y).expect("cell").symbol.clone())
            .collect();
        if let Some(at) = row.find(text) {
            return (u16::try_from(row[..at].chars().count()).expect("fits"), y);
        }
    }
    panic!("{text:?} is not on the screen");
}

#[test]
fn preview_marks_the_target_line_with_a_visible_background() {
    use vibi::ui::style::Modifiers;
    let mut h = Harness::with_size("|a\n", 100, 24);
    let items = vec![LocationItem {
        label: "sample.rs:3:1 text".into(),
        muted: "sample.rs:3:1".len(),
    }];
    h.app.layers.push(Box::new(Picker::new("refs", items)));
    h.app.render().expect("render");
    let theme = h.app.editor.config.theme.clone();
    let screen = &h.app.backend().screen;
    let mut marked = std::collections::BTreeSet::new();
    for y in 0..24 {
        for x in 0..100 {
            let cell = screen.get(x, y).expect("cell");
            assert!(!cell.style.mods.contains(Modifiers::UNDERLINE));
            if x > 55 && cell.style.bg == theme.popup_cursorline.bg {
                marked.insert(y);
            }
        }
    }
    assert_eq!(marked.len(), 1, "one marked row in the preview: {marked:?}");
    assert_ne!(
        theme.popup_cursorline.bg, theme.popup.bg,
        "the mark differs from the popup"
    );
}

#[test]
fn the_location_of_a_row_is_muted_but_the_text_is_not() {
    use vibi::ui::style::Modifiers;
    let mut h = Harness::with_size("|a\n", 100, 24);
    let row = |label: &str| LocationItem {
        label: label.into(),
        muted: label.find(' ').expect("a space"),
    };
    h.app.layers.push(Box::new(Picker::new(
        "refs",
        vec![row("first.rs:3:1 alpha"), row("second.rs:4:2 beta")],
    )));
    h.app.render().expect("render");
    let comment = h.app.editor.config.theme.get("comment").fg;
    let screen = &h.app.backend().screen;
    // The second row is not selected: the comment color.
    let (x, y) = find_text(&h, "second.rs:4:2 beta");
    assert_eq!(screen.get(x, y).expect("cell").style.fg, comment);
    let text_x = x + u16::try_from("second.rs:4:2 ".len()).expect("fits");
    assert_ne!(screen.get(text_x, y).expect("cell").style.fg, comment);
    // The selected row dims its location instead.
    let (x, y) = find_text(&h, "first.rs:3:1 alpha");
    let location = screen.get(x, y).expect("cell").style;
    let text_x = x + u16::try_from("first.rs:3:1 ".len()).expect("fits");
    let text = screen.get(text_x, y).expect("cell").style;
    assert!(location.mods.contains(Modifiers::DIM));
    assert!(!text.mods.contains(Modifiers::DIM));
}

#[test]
fn a_row_without_a_location_is_not_muted() {
    let mut h = Harness::with_size("|a\n", 100, 24);
    h.app.layers.push(Box::new(Picker::new(
        "files",
        vec![TestItem {
            label: "src/main.rs".into(),
            path: None,
        }],
    )));
    h.app.render().expect("render");
    let comment = h.app.editor.config.theme.get("comment").fg;
    let (x, y) = find_text(&h, "src/main.rs");
    assert_ne!(
        h.app.backend().screen.get(x, y).expect("cell").style.fg,
        comment
    );
}

#[test]
fn left_and_right_scroll_the_list_sideways() {
    let mut h = Harness::with_size("|a\n", 100, 24);
    let long = format!("start {} END_OF_LABEL", "x".repeat(60));
    let items = vec![TestItem {
        label: long,
        path: None,
    }];
    h.app.layers.push(Box::new(Picker::new("files", items)));
    h.app.render().expect("render");
    assert!(!h.screen().contains("END_OF_LABEL"), "cut at the pane edge");
    h.keys("<Right><Right><Right><Right><Right><Right>");
    assert!(h.screen().contains("END_OF_LABEL"), "scrolled to the end");
    assert!(!h.screen().contains("start"), "the start is scrolled away");
    h.keys("<Right><Right><Right>");
    assert!(
        h.screen().contains("END_OF_LABEL"),
        "no scroll past the end"
    );
    h.keys("<Left><Left><Left><Left><Left><Left><Left><Left><Left><Left><Left>");
    assert!(h.screen().contains("start"), "back at the start");
    h.keys("<Right>x");
    assert!(h.screen().contains("start"), "typing resets the scroll");
}

#[test]
fn preview_shows_line_numbers() {
    let mut h = Harness::with_size("|a\n", 100, 24);
    let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.rs");
    let items = vec![TestItem {
        label: "tests/fixtures/sample.rs".into(),
        path: Some(sample),
    }];
    h.app.layers.push(Box::new(Picker::new("files", items)));
    h.app.render().expect("render");
    let screen = h.screen();
    assert!(
        screen
            .lines()
            .any(|l| l.contains("│  1 ") || l.contains("│  2 ")),
        "{screen}"
    );
}

#[test]
fn diagnostics_picker_colors_each_row_by_severity() {
    let mut h = Harness::with_size("|fn alpha() {}\nfn beta() {}\n", 100, 18);
    for (severity, message) in [
        (Severity::Error, "err_msg"),
        (Severity::Warning, "warn_msg"),
        (Severity::Hint, "hint_msg"),
    ] {
        h.app.editor.current_mut().1.diagnostics.push(Diagnostic {
            range: (0, 2),
            severity,
            message: message.into(),
            source: None,
            code: None,
        });
    }
    h.keys("<Space>d");
    h.app.render().expect("render");
    let theme = h.app.editor.config.theme.clone();
    let screen = h.screen();
    let screen_cell = |needle: &str| {
        let (y, line) = screen
            .lines()
            .enumerate()
            .find(|(_, l)| l.contains(needle))
            .unwrap_or_else(|| panic!("{needle} on screen:\n{screen}"));
        let x = line.find(needle).expect("column");
        let cell = h
            .app
            .backend()
            .screen
            .get(u16::try_from(x).expect("x"), u16::try_from(y).expect("y"))
            .expect("cell");
        cell.style.fg
    };
    assert_eq!(screen_cell("err_msg"), theme.diagnostic_error.fg);
    assert_eq!(screen_cell("warn_msg"), theme.diagnostic_warning.fg);
    assert_eq!(screen_cell("hint_msg"), theme.message_info.fg);
}

#[test]
fn space_slash_opens_a_live_grep_that_is_not_filtered() {
    let mut h = Harness::with_size("|a\n", 100, 24);
    h.keys("<Space>/");
    assert!(h.app.layers.has("picker"), "the grep picker opens at once");
    assert_eq!(h.app.editor.mode, vibi::editor::mode::Mode::Normal);
    h.keys("word_counts");
    let screen = h.screen();
    assert!(screen.contains("sample.rs"), "{screen}");
    // A fuzzy filter would match these letters in order. A search does not.
    h.keys("_zzzz_not_there");
    assert!(h.screen().contains("0/0"), "{}", h.screen());
    h.keys("<C-u>word_counts");
    assert!(
        h.screen().contains("sample.rs"),
        "a new query searches again"
    );
}

const SOURCE: &str = "fn one() {}\n\nstruct Two { x: u8 }\n\nfn three() {}\n";

/// A harness with `a.rs` (`SOURCE`) and then `b.rs` open, in a new
/// directory. The focus is on `b.rs`.
fn two_files(name: &str) -> Harness {
    let dir = std::env::temp_dir().join(format!("vibi-pickers-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the directory");
    std::fs::write(dir.join("a.rs"), SOURCE).expect("write a.rs");
    std::fs::write(dir.join("b.rs"), "// b\n").expect("write b.rs");
    let mut h = Harness::with_size("|x\n", 200, 24);
    for file in ["a.rs", "b.rs"] {
        h.keys(&format!(":e {}<CR>", dir.join(file).display()));
    }
    h
}

fn name_and_pos(h: &Harness) -> (String, usize) {
    let (view, doc) = h.app.editor.current();
    (doc.display_name(), view.cursors.primary().pos)
}

#[test]
fn symbols_picker_lists_functions_and_types_in_text_order() {
    let mut h = two_files("symbols");
    h.keys("<C-o><Space>s");
    assert_eq!(name_and_pos(&h).0, "a.rs");
    let screen = h.screen();
    let at = |row: &str| {
        screen
            .find(row)
            .unwrap_or_else(|| panic!("{row}: {screen}"))
    };
    let (one, two) = (at("1: fn one() {}"), at("3: struct Two { x: u8 }"));
    assert!(one < two && two < at("5: fn three() {}"), "{screen}");
    h.keys("three<CR>");
    let three = SOURCE.find("fn three").expect("in the text");
    assert_eq!(name_and_pos(&h), ("a.rs".into(), three));
    h.keys("<C-o>");
    assert_eq!(name_and_pos(&h), ("a.rs".into(), 0));
}

#[test]
fn diagnostics_picker_opens_the_file_at_the_place() {
    let mut h = two_files("diagnostics");
    let start = SOURCE.find("Two").expect("in the text");
    h.app
        .editor
        .docs
        .values_mut()
        .find(|d| d.display_name() == "a.rs")
        .expect("a.rs is open")
        .diagnostics
        .push(Diagnostic {
            range: (start, start + 3),
            severity: Severity::Warning,
            message: "never used\nsecond line".into(),
            source: None,
            code: None,
        });
    h.keys("<Space>d");
    let screen = h.screen();
    assert!(screen.contains("a.rs:3:8 [W] never used"), "{screen}");
    assert!(!screen.contains("second line"), "{screen}");
    h.keys("<CR>");
    assert_eq!(name_and_pos(&h), ("a.rs".into(), start));
    h.keys("<C-o>");
    assert_eq!(name_and_pos(&h), ("b.rs".into(), 0));
}

#[test]
fn buffers_picker_marks_a_modified_buffer_and_switches() {
    let mut h = two_files("buffers");
    h.keys("x<Space>b");
    let screen = h.screen();
    assert!(screen.contains("b.rs [+]"), "{screen}");
    assert!(!screen.contains("a.rs [+]"), "{screen}");
    h.keys("a.rs<CR>");
    assert_eq!(name_and_pos(&h), ("a.rs".into(), 0));
}
