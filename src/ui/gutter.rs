//! The view gutter: diagnostic signs, line numbers, git diff bars and
//! spacers, ordered by `Options::gutters`.

use super::editor_view::severity_style;
use super::style::Style;
use super::surface::Surface;
use super::theme::Theme;
use crate::config::options::{GutterKind, Options};
use crate::core::rect::Rect;
use crate::editor::document::Document;
use crate::editor::git::DiffKind;
use crate::editor::view::View;

/// Draw one gutter row for `line` at screen row `y`.
#[expect(
    clippy::too_many_arguments,
    reason = "gutter rendering needs document, options, theme, rect and line indices"
)]
pub fn render(
    surface: &mut Surface,
    doc: &Document,
    opts: &Options,
    theme: &Theme,
    gutter: Rect,
    y: u16,
    line: usize,
    cursor_line: usize,
) {
    if gutter.w == 0 {
        return;
    }
    let mut x = gutter.x;
    for &kind in &opts.gutters {
        let w = View::gutter_col_width(kind, doc, opts);
        if w == 0 || x >= gutter.right() {
            continue;
        }
        let col = Rect::new(x, y, w.min(gutter.right() - x), 1);
        match kind {
            GutterKind::Diagnostics => draw_diagnostic(surface, doc, theme, col, line),
            GutterKind::LineNumbers => draw_number(surface, opts, theme, col, line, cursor_line),
            GutterKind::Diff => draw_diff(surface, doc, theme, col, line),
            GutterKind::Spacer => {}
        }
        x = x.saturating_add(w);
    }
}

/// Draw `●` in the severity color of the worst diagnostic starting on `line`.
fn draw_diagnostic(surface: &mut Surface, doc: &Document, theme: &Theme, col: Rect, line: usize) {
    if let Some(diag) = doc.worst_diagnostic(line) {
        let style = severity_style(theme, diag.severity);
        surface.set_str(col.x, col.y, "●", style, col.right());
    }
}

/// Draw a right-aligned line number (absolute or relative) with one trailing space.
fn draw_number(
    surface: &mut Surface,
    opts: &Options,
    theme: &Theme,
    col: Rect,
    line: usize,
    cursor_line: usize,
) {
    let style = if line == cursor_line {
        theme.gutter_current
    } else {
        theme.gutter
    };
    let num = if opts.relative_number {
        if line == cursor_line && opts.number {
            line + 1
        } else {
            line.abs_diff(cursor_line)
        }
    } else {
        line + 1
    };
    let width = usize::from(col.w).saturating_sub(1);
    let label = format!("{num:>width$} ");
    surface.set_str(col.x, col.y, &label, style, col.right());
}

/// Draw `▎` for a git-changed line.
fn draw_diff(surface: &mut Surface, doc: &Document, theme: &Theme, col: Rect, line: usize) {
    let Some(&kind) = doc.diff_marks.get(&line) else {
        return;
    };
    let style: Style = match kind {
        DiffKind::Added => theme.diff_add,
        DiffKind::Changed => theme.diff_change,
        DiffKind::Deleted => theme.diff_delete,
    };
    surface.set_str(col.x, col.y, "▎", style, col.right());
}
