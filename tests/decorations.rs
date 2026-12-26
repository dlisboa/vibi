//! Statusline segments, gutter kinds, and editor decorations (Task 3.5).

use vibi::config::options::{GutterKind, StatusLayout, StatusSegment};
use vibi::editor::git::{DiffKind, parse_unified_diff};
use vibi::editor::lsp_state::{Diagnostic, Severity};
use vibi::testing::harness::Harness;

#[test]
fn p3_statusline_normal_snapshot() {
    let mut h = Harness::with_size("|fn main() {\n    let x = 1;\n}\n", 72, 10);
    {
        let doc = h.app.editor.current_mut().1;
        doc.path = Some("src/main.rs".into());
        doc.set_language(Some("rust"));
        doc.git_branch = Some("main".to_string());
        doc.diagnostics.push(Diagnostic {
            range: (0, 2),
            severity: Severity::Error,
            message: "test error".to_string(),
            source: None,
            code: None,
        });
        doc.diagnostics.push(Diagnostic {
            range: (12, 15),
            severity: Severity::Warning,
            message: "test warning".to_string(),
            source: None,
            code: None,
        });
    }
    h.app.editor.config.options.statusline = StatusLayout {
        left: vec![
            StatusSegment::Mode,
            StatusSegment::FileName,
            StatusSegment::Modified,
            StatusSegment::GitBranch,
            StatusSegment::Recording,
            StatusSegment::Cursors,
        ],
        center: vec![],
        right: vec![
            StatusSegment::Diagnostics,
            StatusSegment::Search,
            StatusSegment::FileType,
            StatusSegment::LineEnding,
            StatusSegment::Encoding,
            StatusSegment::Position,
            StatusSegment::Percent,
        ],
    };
    h.keys("/let<CR>");
    h.assert_screen("p3_statusline_normal");
}

#[test]
fn p3_statusline_insert_recording_snapshot() {
    let mut h = Harness::with_size("|hello\nworld\n", 72, 8);
    h.keys("qqix");
    h.assert_screen("p3_statusline_insert_recording");
}

#[test]
fn p3_indent_guides_snapshot() {
    let code = "fn demo(a: i32) {\n    if a > 0 {\n        println!(\"{a}\");\n    }\n}\n";
    let mut h = Harness::with_size(&format!("|{code}"), 48, 10);
    h.app.editor.config.options.indent_guides = true;
    h.app.render().expect("render");
    h.assert_screen("p3_indent_guides");
}

#[test]
fn p3_wrap_snapshot_and_gj_gk() {
    let long = "alpha beta gamma delta epsilon zeta eta theta\nsecond\n";
    let mut h = Harness::with_size(&format!("|{long}"), 24, 8);
    h.app.editor.config.options.soft_wrap = true;
    h.app.render().expect("render");
    h.assert_screen("p3_wrap");

    // gj moves down one screen row inside the same buffer line; j jumps to line 2.
    h.keys("gj");
    let screen_pos = h.app.editor.current().0.cursors.primary().pos;
    let screen_line = h.app.editor.current().1.text.char_to_line(screen_pos);
    assert_eq!(screen_line, 0, "gj stays on wrapped line 0");
    assert!(screen_pos > 0, "gj moved forward into wrapped segment");

    h.keys("gk");
    assert_eq!(h.app.editor.current().0.cursors.primary().pos, 0);

    h.keys("j");
    let buffer_pos = h.app.editor.current().0.cursors.primary().pos;
    assert_eq!(
        h.app.editor.current().1.text.char_to_line(buffer_pos),
        1,
        "j moves by buffer line even with soft_wrap"
    );
}

#[test]
fn bracket_match_highlight_scope_at_pos() {
    let mut h = Harness::with_size("|(a + (b))\n", 30, 6);
    h.app.render().expect("render");
    let frame = &h.app.backend().screen;
    let theme = &h.app.editor.config.theme;
    // Gutter is 4 cols ("  1 "), so '(' is at x=4 and matching ')' is at x=12.
    let open = frame.get(4, 0).expect("open paren cell");
    let close = frame.get(12, 0).expect("close paren cell");
    let middle = frame.get(5, 0).expect("char 'a' cell");
    assert_eq!(open.style.bg, theme.match_bracket.bg);
    assert_eq!(close.style.bg, theme.match_bracket.bg);
    assert_ne!(middle.style.bg, theme.match_bracket.bg);
}

#[test]
fn relative_numbers_whitespace_colorcolumn_and_diff_gutter() {
    let mut h = Harness::with_size("one\n|two\tthree\nfour\n", 36, 8);
    {
        let opts = &mut h.app.editor.config.options;
        opts.relative_number = true;
        opts.show_whitespace = true;
        opts.colorcolumn = Some(8);
        opts.gutters = vec![
            GutterKind::Diagnostics,
            GutterKind::LineNumbers,
            GutterKind::Diff,
        ];
        h.app
            .editor
            .current_mut()
            .1
            .diff_marks
            .insert(1, DiffKind::Added);
    }
    h.app.render().expect("render");
    let screen = h.screen();
    assert!(screen.contains('→'), "tab rendered as arrow:\n{screen}");
    assert!(screen.contains('⏎'), "newline rendered:\n{screen}");
    assert!(screen.contains('▎'), "diff gutter marker shown:\n{screen}");
    let lines: Vec<&str> = screen.lines().collect();
    assert!(
        lines[0].trim_start().starts_with('1'),
        "line above is rel 1: {}",
        lines[0]
    );
    assert!(
        lines[1].trim_start().starts_with('2'),
        "cursor line shows abs 2: {}",
        lines[1]
    );
    assert!(
        lines[2].trim_start().starts_with('1'),
        "line below is rel 1: {}",
        lines[2]
    );

    let diff = parse_unified_diff(
        "@@ -0,0 +1,2 @@\n+a\n+b\n@@ -5,1 +7,1 @@\n-x\n+y\n@@ -10,2 +11,0 @@\n-d\n",
    );
    assert_eq!(diff.get(&0), Some(&DiffKind::Added));
    assert_eq!(diff.get(&1), Some(&DiffKind::Added));
    assert_eq!(diff.get(&6), Some(&DiffKind::Changed));
    assert_eq!(diff.get(&10), Some(&DiffKind::Deleted));
}

#[test]
fn a_cursor_after_a_full_wrapped_row_stays_on_the_screen() {
    // The gutter has 4 cells, so 10 chars fill a row.
    let mut h = Harness::with_size("|0123456789\nabc\n", 14, 6);
    let mut cursor_after = |keys: &str| {
        h.keys(keys);
        h.app.backend().cursor.pos
    };
    let on_last_char = Some((13, 0));
    assert_eq!(cursor_after(":set wrap<CR>$"), on_last_char);
    assert_eq!(cursor_after("a"), on_last_char, "there is no cell after it");
    assert_eq!(
        cursor_after("x"),
        Some((5, 1)),
        "after `x`, on the next row"
    );
    assert_eq!(cursor_after("<Esc>j$"), Some((6, 2)));
}
