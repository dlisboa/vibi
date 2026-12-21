//! Polished LSP UI tests (Task 3.7): Markdown rendering, completion menu
//! with kind icons and docs, undercurl escape sequences, inline diagnostics
//! and LSP progress spinner.

use vibi::config::options::InlineDiagnostics;
use vibi::config::themes;
use vibi::editor::lsp_state::{Diagnostic, Severity};
use vibi::term::backend::{Backend, TerminalBackend};
use vibi::testing::harness::Harness;
use vibi::testing::vt::Screen;
use vibi::ui::markdown::{MdLine, render_lines};
use vibi::ui::menu::Line;
use vibi::ui::menu::{ActionMenu, CompletionEntry};
use vibi::ui::style::Modifiers;
use vibi::ui::surface::Surface;

#[test]
fn markdown_render_code_block() {
    let theme = themes::dark();
    let md = "# Title\n\nSome **bold** and `code` text.\n\n```rust\nfn demo() {\n    let s = \"hi\";\n}\n```";
    let lines = text_lines(&render_lines(md, 60, &theme));
    let joined: String = lines
        .iter()
        .map(|l| l.spans.iter().map(|s| s.text.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(joined.contains("Title"), "heading text:\n{joined}");
    assert!(joined.contains("fn demo()"), "code block:\n{joined}");

    let heading_span = &lines[0].spans[0];
    assert!(heading_span.style.mods.contains(Modifiers::BOLD));

    #[cfg(feature = "lang-rust")]
    {
        let fn_span = lines
            .iter()
            .flat_map(|l| &l.spans)
            .find(|s| s.text == "fn")
            .expect("highlighted `fn` span");
        assert_eq!(fn_span.style.fg, theme.get("keyword").fg);
    }
}

/// The text rows of rendered Markdown, without the rules.
fn text_lines(rows: &[MdLine]) -> Vec<Line> {
    rows.iter()
        .filter_map(|r| match r {
            MdLine::Text(line) => Some(line.clone()),
            MdLine::Rule => None,
        })
        .collect()
}

fn plain(row: &MdLine) -> String {
    match row {
        MdLine::Text(line) => line.spans.iter().map(|s| s.text.as_str()).collect(),
        MdLine::Rule => "<rule>".to_string(),
    }
}

#[test]
fn markdown_code_block_keeps_indentation() {
    let theme = themes::dark();
    let md = "```rust\npub struct Config {\n    pub options: Options,\n}\n```";
    let rows: Vec<String> = render_lines(md, 60, &theme).iter().map(plain).collect();
    assert_eq!(
        rows,
        ["pub struct Config {", "    pub options: Options,", "}"]
    );
}

#[test]
fn markdown_inline_code_has_a_theme_color() {
    for theme in [themes::dark(), themes::light()] {
        let rows = text_lines(&render_lines("Use `Config` here.", 60, &theme));
        let code = rows[0]
            .spans
            .iter()
            .find(|s| s.text == "Config")
            .expect("a `Config` span");
        assert!(code.style.fg.is_some(), "markup.raw has a color");
        assert_ne!(code.style.fg, theme.popup.fg);
    }
}

#[test]
fn markdown_horizontal_rules() {
    let theme = themes::dark();
    for rule in ["---", "***", "___", "- - -", "  ----"] {
        let md = format!("Above.\n\n{rule}\n\nBelow.");
        let rows: Vec<String> = render_lines(&md, 60, &theme).iter().map(plain).collect();
        assert_eq!(rows, ["Above.", "", "<rule>", "", "Below."], "{rule:?}");
    }
    let rows: Vec<String> = render_lines("--", 60, &theme).iter().map(plain).collect();
    assert_eq!(rows, ["--"], "two dashes are text");
}

#[test]
fn completion_menu_snapshot() {
    let mut h = Harness::with_size("|fn main() {\n    pr\n}\n", 72, 16);
    h.keys("jA");
    let entries = vec![
        CompletionEntry {
            label: "println!".into(),
            kind: Some(3),
            detail: Some("macro_rules! println".into()),
            doc: Some("Prints to standard output, with a newline.".into()),
        },
        CompletionEntry {
            label: "print!".into(),
            kind: Some(3),
            detail: Some("macro_rules! print".into()),
            doc: Some("Prints to standard output.".into()),
        },
        CompletionEntry {
            label: "process".into(),
            kind: Some(9),
            detail: Some("mod std::process".into()),
            doc: None,
        },
    ];
    let pos = h.app.editor.current().0.cursors.primary().pos;
    h.app.layers.push(Box::new(ActionMenu::completion(
        pos.saturating_sub(2),
        entries,
        (10, 1),
    )));
    h.app.render().expect("render");
    h.assert_screen("p3_completion_menu");
}

#[test]
fn undercurl_emitted() {
    let mut h = Harness::with_size("|let bad = 1;\n", 40, 6);
    h.app.editor.current_mut().1.diagnostics.push(Diagnostic {
        range: (4, 7),
        severity: Severity::Error,
        message: "unknown symbol".into(),
        source: None,
        code: None,
    });
    h.app.render().expect("render");
    let frame = &h.app.backend().screen;
    let cursor = h.app.backend().cursor;
    let prev = Surface::new(frame.area);
    let mut term = TerminalBackend::new(Vec::new(), (40, 6)).with_truecolor(true);
    term.draw(frame, &prev, cursor).expect("draw");
    let bytes = term.into_inner();
    let raw = String::from_utf8_lossy(&bytes);
    assert!(raw.contains("4:3"), "CSI 4:3 undercurl emitted: {raw:?}");

    let mut vt = Screen::new(40, 6);
    vt.feed(&bytes);
    assert!(
        vt.unsupported.is_empty(),
        "unsupported sequences: {:?}",
        vt.unsupported
    );
    // Gutter is 5 cols ("●  1 "), so "bad" starts at x = 5 + 4 = 9.
    let cell = vt.surface.get(9, 0).expect("undercurled cell");
    assert!(cell.style.mods.contains(Modifiers::UNDERCURL));
    assert_eq!(
        cell.style.underline_color,
        h.app.editor.config.theme.diagnostic_error.fg
    );
}

#[test]
fn inline_diagnostic_cursorline_only() {
    let mut h = Harness::with_size("|let a = 1;\nlet b = 2;\n", 60, 8);
    {
        let doc = h.app.editor.current_mut().1;
        doc.diagnostics.push(Diagnostic {
            range: (4, 5),
            severity: Severity::Error,
            message: "unused a".into(),
            source: None,
            code: None,
        });
        doc.diagnostics.push(Diagnostic {
            range: (15, 16),
            severity: Severity::Warning,
            message: "unused b".into(),
            source: None,
            code: None,
        });
    }
    h.app.render().expect("render");
    let screen = h.screen();
    assert!(
        screen.contains("■ unused a"),
        "cursor line shown:\n{screen}"
    );
    assert!(
        !screen.contains("■ unused b"),
        "other line hidden in CursorLine mode:\n{screen}"
    );

    h.app.editor.config.options.inline_diagnostics = InlineDiagnostics::All;
    h.app.render().expect("render");
    let all = h.screen();
    assert!(
        all.contains("■ unused a") && all.contains("■ unused b"),
        "{all}"
    );

    h.app.editor.config.options.inline_diagnostics = InlineDiagnostics::Off;
    h.app.render().expect("render");
    let off = h.screen();
    assert!(!off.contains("■ unused"), "{off}");
}
