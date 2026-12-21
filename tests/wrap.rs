//! Smart soft wrap: word boundaries, hanging indent, wrap indicator,
//! cursor coordinates, `gj`/`gk` motion, highlights, and `:set` options.

use vibi::editor::lsp_state::{Diagnostic, Severity};
use vibi::syntax::Syntax;
use vibi::testing::harness::Harness;

/// Render and return the visible text rows (excluding the status line).
fn screen_rows(h: &mut Harness) -> Vec<String> {
    h.app.render().expect("render");
    let screen = h.screen();
    let mut lines: Vec<String> = screen.lines().map(ToString::to_string).collect();
    lines.pop();
    lines
}

#[test]
fn word_boundary_wrap_and_overlong_word_fallback() {
    let text = "alpha beta supercalifragilistic end\n";
    let mut h = Harness::with_size(&format!("|{text}"), 22, 8);
    h.keys(":set wrap<CR>");
    let rows = screen_rows(&mut h);
    // Gutter is 4 cols ("  1 "), body is 18 cols.
    // Row 0: "alpha beta " (11 cols; next word is 20 cols > 18).
    // Row 1: "↪ supercalifragili" (2 + 16 = 18 cols).
    // Row 2: "↪ stic end"
    assert_eq!(rows[0], "  1 alpha beta");
    assert_eq!(rows[1], "    ↪ supercalifragili");
    assert_eq!(rows[2], "    ↪ stic end");

    // `:set nolbr` disables word-boundary wrapping and splits mid-word.
    h.keys(":set nolbr<CR>");
    let col_rows = screen_rows(&mut h);
    assert_eq!(col_rows[0], "  1 alpha beta superca");
}

#[test]
fn hanging_indent_and_wrap_indicator_style_and_toggle() {
    let code = "    let total = first_value + second_value;\n";
    let mut h = Harness::with_size(&format!("|{code}"), 30, 8);
    h.keys(":set wrap<CR>");
    let rows = screen_rows(&mut h);
    // Gutter 4, body 26.
    // Row 0: "    let total = " (16 cols; "first_value" would reach 27 > 26).
    // Row 1: 4 indent + "↪ " + "first_value + " (4 + 2 + 14 = 20 cols).
    // Row 2: 4 indent + "↪ " + "second_value;"
    assert_eq!(rows[0], "  1     let total =");
    assert_eq!(rows[1], "        ↪ first_value +");
    assert_eq!(rows[2], "        ↪ second_value;");

    // Check the indicator cell uses the muted `theme.wrap_indicator` foreground.
    let frame = &h.app.backend().screen;
    let theme = &h.app.editor.config.theme;
    // Row 1: gutter 4 + indent 4 = x=8 has '↪'.
    let ind_cell = frame.get(8, 1).expect("indicator cell");
    assert_eq!(ind_cell.symbol, "↪");
    assert_eq!(ind_cell.style.fg, theme.wrap_indicator.fg);

    // `:set nobri` removes the hanging indent while keeping the indicator.
    h.keys(":set nobri<CR>");
    let no_indent = screen_rows(&mut h);
    assert_eq!(no_indent[1], "    ↪ first_value +");

    // Clearing `wrap_indicator` hides the indicator cleanly.
    h.app.editor.config.options.wrap_indicator = None;
    h.keys(":set bri<CR>");
    let no_ind = screen_rows(&mut h);
    assert_eq!(no_ind[1], "        first_value +");
}

#[test]
fn tabs_and_wide_chars_align_cursor_and_wrap_cleanly() {
    let line = "\t日本語 alpha beta gamma\n";
    let mut h = Harness::with_size(&format!("|{line}"), 20, 8);
    // Gutter 4, body 16. '\t' = 4, '日本語' = 6, ' ' = 1 -> 11 cols, "alpha " -> 17 > 16.
    h.keys(":set wrap<CR>");
    let rows = screen_rows(&mut h);
    assert_eq!(rows[0], "  1     日本語");
    // Indent 4 (from tab) + "↪ " (2) = 6 prefix, 10 content cols -> "alpha " (6), then "beta gamma" (10).
    assert_eq!(rows[1], "        ↪ alpha");
    assert_eq!(rows[2], "        ↪ beta gamma");

    // Move cursor to 'a' of "alpha" (char 5: '\t'=0, '日'=1, '本'=2, '語'=3, ' '=4, 'a'=5).
    h.keys("fa");
    assert_eq!(h.app.editor.current().0.cursors.primary().pos, 5);
    h.app.render().expect("render");
    // Gutter 4 + indent 4 + indicator 2 = x=10, y=1.
    assert_eq!(h.app.backend().cursor.pos, Some((10, 1)));
}

#[test]
fn gj_and_gk_keep_visual_column_across_wrapped_rows_and_indents() {
    let text = "    alpha beta gamma delta epsilon\nnext\n";
    let mut h = Harness::with_size(&format!("|{text}"), 24, 8);
    // Gutter 4, body 20.
    // Row 0: "    alpha beta " (chars 0..15)
    // Row 1: "    ↪ gamma delta " (prefix 6, chars 15..27)
    // Row 2: "    ↪ epsilon" (prefix 6, chars 27..34)
    h.keys(":set wrap<CR>");
    let rows = screen_rows(&mut h);
    assert_eq!(rows[0], "  1     alpha beta");
    assert_eq!(rows[1], "        ↪ gamma delta");
    assert_eq!(rows[2], "        ↪ epsilon");
    assert_eq!(rows[3], "  2 next");

    // Move cursor to 'p' of "alpha" (char 6, body screen x = 6).
    h.keys("fp");
    h.app.render().expect("render");
    assert_eq!(h.app.backend().cursor.pos, Some((4 + 6, 0)));

    // gj moves straight down to screen x = 6 on row 1 -> 'g' of "gamma" (char 15).
    h.keys("gj");
    assert_eq!(h.app.editor.current().0.cursors.primary().pos, 15);
    h.app.render().expect("render");
    assert_eq!(h.app.backend().cursor.pos, Some((4 + 6, 1)));

    // gj again moves straight down to screen x = 6 on row 2 -> 'e' of "epsilon" (char 27).
    h.keys("gj");
    assert_eq!(h.app.editor.current().0.cursors.primary().pos, 27);
    h.app.render().expect("render");
    assert_eq!(h.app.backend().cursor.pos, Some((4 + 6, 2)));

    // gj again crosses to line 2 ("next"), clamping to 't' (last char of line 2).
    h.keys("gj");
    let pos = h.app.editor.current().0.cursors.primary().pos;
    assert_eq!(h.app.editor.current().1.text.char_to_line(pos), 1);

    // Three gk steps return to 'p' of "alpha" (char 6) thanks to preserved want_col.
    h.keys("3gk");
    assert_eq!(h.app.editor.current().0.cursors.primary().pos, 6);
}

#[test]
fn selection_and_search_highlights_align_with_wrapped_rows() {
    let text = "    alpha beta gamma delta\n";
    let mut h = Harness::with_size(&format!("|{text}"), 24, 8);
    // Gutter 4, body 20.
    // Row 0: "    alpha beta " (chars 0..15)
    // Row 1: "    ↪ gamma delta" (indent 4, indicator 2 -> text starts at x = 4 + 6 = 10)
    h.keys(":set wrap<CR>");
    // Search for "gamma": matches chars 15..20 on row 1 at screen x = 10..15.
    h.keys("/gamma<CR>");
    h.app.render().expect("render");
    let frame = &h.app.backend().screen;
    let theme = &h.app.editor.config.theme;
    // Wrap indicator at x=8..10 must NOT receive search highlight.
    assert_ne!(
        frame.get(8, 1).expect("ind").style.bg,
        theme.search_match.bg
    );
    // 'g'..'a' of "gamma" at x=10..15 MUST receive search highlight.
    for x in 10..15 {
        assert_eq!(
            frame.get(x, 1).expect("match cell").style.bg,
            theme.search_match.bg,
            "search highlight at x={x}"
        );
    }
    // Space after "gamma" at x=15 must NOT receive search highlight.
    assert_ne!(
        frame.get(15, 1).expect("after match").style.bg,
        theme.search_match.bg
    );

    // Visual selection spanning across the wrap boundary: from "beta" (char 10) to "gamma" (char 19).
    h.keys(":noh<CR>010lv9l");
    h.app.render().expect("render");
    let frame = &h.app.backend().screen;
    let theme = &h.app.editor.config.theme;
    // Row 0: "beta " is at body cols 10..15 -> x = 14..19. Trailing pad x=19..24 must NOT highlight.
    assert_eq!(frame.get(14, 0).expect("b").style.bg, theme.selection.bg);
    assert_ne!(
        frame.get(20, 0).expect("wrap pad").style.bg,
        theme.selection.bg
    );
    // Row 1: indicator at x=8 must NOT highlight; "gamma" at x=10..15 MUST highlight.
    assert_ne!(frame.get(8, 1).expect("ind").style.bg, theme.selection.bg);
    for x in 10..15 {
        assert_eq!(
            frame.get(x, 1).expect("sel cell").style.bg,
            theme.selection.bg,
            "selection highlight at x={x}"
        );
    }
}

#[test]
fn syntax_indent_guides_and_inline_diagnostic_on_wrapped_line() {
    let code = "    let answer = \"wrapped_string_value\";\n";
    let mut h = Harness::with_size(&format!("|{code}"), 32, 8);
    {
        let doc = h.app.editor.current_mut().1;
        doc.path = Some("demo.rs".into());
        doc.syntax = Syntax::parse(&doc.text, "rust");
        doc.diagnostics.push(Diagnostic {
            range: (4, 7),
            severity: Severity::Error,
            message: "unused".to_string(),
            source: None,
            code: None,
        });
    }
    h.keys(":set wrap ig<CR>");
    h.app.render().expect("render");
    let frame = &h.app.backend().screen;
    let theme = &h.app.editor.config.theme;
    // Gutter is 5 cols ("●  1 ") because of the diagnostic sign; body starts at x=5 (width 27).
    // Row 0: "    let answer = " (17 cols; string literal is 23 cols -> wraps to row 1).
    // Row 1: 4 indent + "↪ " + "\"wrapped_string_value\";" -> '"' starts at x = 5 + 6 = 11.
    // Indent guide continues onto continuation row 1 at body col 0 (x=5).
    assert_eq!(frame.get(5, 1).expect("guide").symbol, "│");
    // Keyword `let` on row 0 at x=9 has keyword syntax color.
    assert_eq!(
        frame.get(9, 0).expect("let").style.fg,
        theme.get("keyword").fg
    );
    // String literal on continuation row 1 at x=11 has string syntax color; indicator keeps its own.
    assert_eq!(
        frame.get(9, 1).expect("ind").style.fg,
        theme.wrap_indicator.fg
    );
    assert_eq!(
        frame.get(11, 1).expect("quote").style.fg,
        theme.get("string").fg
    );
    // Inline diagnostic appears only on the last wrapped row, not row 0.
    let screen = h.screen();
    let lines: Vec<&str> = screen.lines().collect();
    assert!(!lines[0].contains("■ unused"), "not on row 0:\n{screen}");
    assert!(
        lines.iter().skip(1).any(|l| l.contains("■ unused")),
        "on last wrapped row:\n{screen}"
    );
}

#[test]
fn bracket_match_highlights_across_wrapped_rows() {
    let code = "    call(alpha, beta, gamma);\n";
    let mut h = Harness::with_size(&format!("|{code}"), 24, 8);
    // Gutter 4, body 20.
    // Row 0: "    call(alpha, " (16 cols; '(' is at char 8 -> x = 4 + 8 = 12).
    // Row 1: "    ↪ beta, gamma);" (indent 4, ind 2 -> prefix 6, ')' is at col 12 of row 1 -> x = 4 + 6 + 11 = 21).
    h.keys(":set wrap<CR>f(");
    h.app.render().expect("render");
    let frame = &h.app.backend().screen;
    let theme = &h.app.editor.config.theme;
    assert_eq!(frame.get(12, 0).expect("open paren").symbol, "(");
    assert_eq!(
        frame.get(12, 0).expect("open paren").style.bg,
        theme.match_bracket.bg
    );
    assert_eq!(frame.get(21, 1).expect("close paren").symbol, ")");
    assert_eq!(
        frame.get(21, 1).expect("close paren").style.bg,
        theme.match_bracket.bg
    );
}

#[test]
fn wrapped_lines_above_cursor_scroll_into_view() {
    let long = "alpha beta gamma delta epsilon zeta eta theta iota kappa\n";
    let text = format!("{long}{long}target\n");
    let mut h = Harness::with_size(&format!("|{text}"), 22, 6);
    h.keys(":set wrap<CR>G");
    h.app.render().expect("render");
    assert!(
        h.app.backend().cursor.pos.is_some(),
        "cursor on line 3 stays visible even when lines 1-2 wrap past screen height:\n{}",
        h.screen()
    );
    assert!(
        h.screen().contains("target"),
        "target line is visible:\n{}",
        h.screen()
    );
}
