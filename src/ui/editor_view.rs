//! Draw one view: the gutter, the text lines, decorations and the status line.
//!
//! Each text line is drawn from its first visible display column (`View::left_col`),
//! or wrapped across screen rows when `Options::soft_wrap` is on. A tab becomes
//! spaces up to the next tab stop (or `→` with `show_whitespace`), and a control
//! char becomes `^X`, matching `core::width`.

use std::ops::Range;

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

use super::highlight::{StyledRange, styled_ranges};
use super::style::{Modifiers, Style};
use super::surface::Surface;
use super::{gutter, statusline};
use crate::config::options::InlineDiagnostics;
use crate::core::grapheme::grapheme_width;
use crate::core::motion::bracket_match;
use crate::core::position::{char_to_pos, last_line, line_bounds, line_len_no_eol};
use crate::core::rect::Rect;
use crate::core::search::matches_in_line;
use crate::core::selection::{Span, selection_spans};
use crate::core::width::char_width;
use crate::editor::Editor;
use crate::editor::document::Document;
use crate::editor::inlay::{LinePiece, VisualLine};
use crate::editor::lsp_state::Severity;
use crate::editor::mode::Mode;
use crate::editor::view::View;

/// Draw `view`. Return the screen position of its primary cursor, if visible.
pub fn render(
    editor: &Editor,
    view: &View,
    surface: &mut Surface,
    focused: bool,
) -> Option<(u16, u16)> {
    let doc = editor.docs.get(&view.doc)?;
    let opts = &editor.config.options;
    let text_area = view.text_area();
    let (gutter_rect, body) = text_area.split_left(View::gutter_width_for(doc, opts));
    let primary = view.cursors.primary().pos.min(doc.text.len_chars());
    let bracket_pair = (focused && opts.match_brackets)
        .then(|| bracket_match(&doc.text, primary).map(|m| (primary, m)))
        .flatten();
    let rows = view.top_line..view.top_line + usize::from(text_area.h);
    let ctx = ViewCtx {
        editor,
        doc,
        view,
        highlights: syntax_styles(editor, doc, rows),
        text: &doc.text,
        text_area,
        gutter: gutter_rect,
        body,
        cursor_line: doc.text.char_to_line(primary),
        bracket_pair,
        focused,
    };
    let cursor = if opts.soft_wrap && body.w > 0 {
        render_wrapped(&ctx, surface, primary)
    } else {
        for y in 0..text_area.h {
            let row = ctx.row(y, view.top_line + usize::from(y), view.left_col);
            draw_row(&ctx, surface, row, true);
        }
        cursor_cell(&ctx, primary)
    };
    statusline::render(editor, view, doc, surface, focused);
    cursor
}

/// The inputs that each row of a view needs.
struct ViewCtx<'a> {
    editor: &'a Editor,
    doc: &'a Document,
    view: &'a View,
    /// The syntax spans on the screen, in paint order, with their styles.
    highlights: Vec<StyledRange>,
    text: &'a Rope,
    text_area: Rect,
    gutter: Rect,
    body: Rect,
    cursor_line: usize,
    /// Matching bracket positions `(cursor, partner)` when `match_brackets` is on.
    bracket_pair: Option<(usize, usize)>,
    focused: bool,
}

impl<'a> ViewCtx<'a> {
    fn visual_line(&self, line: usize) -> VisualLine<'a> {
        self.editor.visual_line(self.doc, line)
    }

    /// The screen row `y` of the text area, which shows `line` from display
    /// column `left`.
    fn row(&self, y: u16, line: usize, left: usize) -> Row {
        Row {
            cells: Rect::new(self.body.x, self.body.y + y, self.body.w, 1),
            line,
            left,
        }
    }

    /// True if `line` has the background of the cursor line.
    fn has_cursorline(&self, line: usize) -> bool {
        self.focused && self.editor.config.options.cursorline && line == self.cursor_line
    }
}

/// One screen row, and the part of the text that it shows.
#[derive(Debug, Clone, Copy)]
struct Row {
    /// The cells for the text, without the gutter.
    cells: Rect,
    /// The line of the text.
    line: usize,
    /// The display column of the line in the first cell.
    left: usize,
}

impl Row {
    /// The screen column of the display column `col`, if the row shows it.
    fn x_of(self, col: usize) -> Option<u16> {
        let dx = u16::try_from(col.checked_sub(self.left)?).ok()?;
        (dx < self.cells.w).then(|| self.cells.x + dx)
    }
}

/// One styled text run fed to `draw_segments`.
struct Segment {
    text: String,
    style: Style,
    is_virtual: bool,
}

impl Segment {
    fn real(text: String, style: Style) -> Self {
        Self {
            text,
            style,
            is_virtual: false,
        }
    }

    /// The chars `range` of the document, with no style yet.
    fn plain(text: &Rope, range: Range<usize>) -> Self {
        Self::real(text.slice(range).to_string(), Style::new())
    }
}

/// Draw lines with `soft_wrap` on and return the primary cursor screen cell.
fn render_wrapped(ctx: &ViewCtx<'_>, surface: &mut Surface, primary: usize) -> Option<(u16, u16)> {
    let width = usize::from(ctx.body.w);
    let last = last_line(ctx.text);
    let at = char_to_pos(ctx.text, primary);
    let cursor_col = ctx.visual_line(at.line).col_of(at.col);
    // The line and the left column of each screen row. An empty line and a
    // `~` have one row.
    let starts = (ctx.view.top_line..).flat_map(|line| {
        let cols = if line > last {
            0
        } else {
            ctx.visual_line(line).width()
        };
        let lefts = (0..cols.max(1)).step_by(width);
        lefts.map(move |left| (line, left))
    });
    let mut cursor = None;
    for (y, (line, left)) in (0..ctx.body.h).zip(starts) {
        let row = ctx.row(y, line, left);
        draw_row(ctx, surface, row, left == 0);
        if line == at.line
            && line <= last
            && let Some(x) = row.x_of(cursor_col)
        {
            cursor = Some((x, row.cells.y));
        }
    }
    cursor
}

/// Draw one screen row. Only the first row of a line has the gutter.
fn draw_row(ctx: &ViewCtx<'_>, surface: &mut Surface, row: Row, is_first: bool) {
    let config = &ctx.editor.config;
    let (y, right) = (row.cells.y, row.cells.right());
    if row.line > last_line(ctx.text) {
        // The `~` is in the first column of the window, as in Vim.
        surface.set_str(ctx.gutter.x, y, "~", config.theme.tilde, right);
        return;
    }
    if is_first {
        let gutter = Rect::new(ctx.gutter.x, y, ctx.gutter.w, 1);
        gutter::render(surface, ctx.doc, config, gutter, row.line, ctx.cursor_line);
    }
    let has_sub = draw_line(ctx, surface, row);
    // Windows without the focus are not dimmed: the status line shows the focus.
    if !has_sub {
        draw_syntax(ctx, surface, row);
    }
    draw_decorations(ctx, surface, row);
}

/// Apply cursorline, colorcolumn, indent guides, brackets, selections and search.
fn draw_decorations(ctx: &ViewCtx<'_>, surface: &mut Surface, row: Row) {
    let theme = &ctx.editor.config.theme;
    let opts = &ctx.editor.config.options;
    let y = row.cells.y;
    if opts.indent_guides {
        draw_indent_guides(ctx, surface, row);
    }
    if let Some(x) = opts
        .colorcolumn
        .and_then(|column| row.x_of(column.checked_sub(1)?))
    {
        surface.set_style(Rect::new(x, y, 1, 1), theme.colorcolumn);
    }
    if ctx.has_cursorline(row.line) {
        let window_row = Rect::new(ctx.text_area.x, y, ctx.text_area.w, 1);
        surface.set_style(window_row, theme.cursorline);
    }
    draw_bracket_pair(ctx, surface, row);
    if ctx.focused {
        draw_selections(ctx, surface, row);
        draw_secondary_cursors(ctx, surface, row);
    }
    draw_search_matches(ctx, surface, row);
    draw_diagnostic_undercurl(ctx, surface, row);
    draw_inline_diagnostic(ctx, surface, row);
}

/// Apply `UNDERCURL` with severity underline color to the diagnostics on the row.
fn draw_diagnostic_undercurl(ctx: &ViewCtx<'_>, surface: &mut Surface, row: Row) {
    let line = line_bounds(ctx.text, row.line);
    let theme = &ctx.editor.config.theme;
    for diag in &ctx.doc.diagnostics {
        let (s, e) = (diag.range.0.max(line.start), diag.range.1.min(line.end));
        if s >= line.end || diag.range.1 <= line.start {
            continue;
        }
        // An empty range covers the char at its start.
        let end = e.max(s + 1);
        let mut style = Style::new().add(Modifiers::UNDERCURL);
        style.underline_color = severity_style(theme, diag.severity).fg;
        style_span(ctx, surface, row, (s, end), style);
    }
}

/// Draw truncated `■ message` at the end of the line according to `inline_diagnostics`.
fn draw_inline_diagnostic(ctx: &ViewCtx<'_>, surface: &mut Surface, row: Row) {
    let config = &ctx.editor.config;
    let show = match config.options.inline_diagnostics {
        InlineDiagnostics::Off => false,
        InlineDiagnostics::CursorLine => ctx.focused && row.line == ctx.cursor_line,
        InlineDiagnostics::All => true,
    };
    if !show {
        return;
    }
    let Some(diag) = ctx.doc.worst_diagnostic(row.line) else {
        return;
    };
    let right = row.cells.right();
    let end_col = ctx.visual_line(row.line).width() + 2;
    let Some(x) = row.x_of(end_col).filter(|x| x + 3 < right) else {
        return;
    };
    let mut style = severity_style(&config.theme, diag.severity);
    if ctx.has_cursorline(row.line) {
        style = style.patch(config.theme.cursorline);
    }
    let text = format!("■ {}", diag.message.lines().next().unwrap_or(""));
    surface.set_str(x, row.cells.y, &text, style, right);
}

/// Highlight the cursor's bracket and its match if they are on the row.
fn draw_bracket_pair(ctx: &ViewCtx<'_>, surface: &mut Surface, row: Row) {
    let Some((a, b)) = ctx.bracket_pair else {
        return;
    };
    let style = ctx.editor.config.theme.match_bracket;
    for pos in [a, b] {
        if ctx.text.char_to_line(pos) == row.line {
            style_span(ctx, surface, row, (pos, pos + 1), style);
        }
    }
}

/// Draw `│` indent guides inside leading whitespace at multiples of the
/// document's indent width.
fn draw_indent_guides(ctx: &ViewCtx<'_>, surface: &mut Surface, row: Row) {
    let opts = &ctx.editor.config.options;
    let tab = ctx.doc.effective_tab_width(opts);
    let step = ctx.doc.effective_indent_width(opts);
    let indent = leading_indent(ctx.text, row.line, tab);
    let style = ctx.editor.config.theme.indent_guide;
    for x in (0..indent).step_by(step).filter_map(|col| row.x_of(col)) {
        surface.set_str(x, row.cells.y, "│", style, row.cells.right());
    }
}

/// Leading indentation of `line` in display columns. Blank lines inherit the
/// minimum indentation of the nearest non-blank lines above and below.
fn leading_indent(text: &Rope, line: usize, tab: usize) -> usize {
    if let Some(w) = raw_indent(text, line, tab) {
        return w;
    }
    let above = (0..line).rev().find_map(|l| raw_indent(text, l, tab));
    let below = (line + 1..=last_line(text)).find_map(|l| raw_indent(text, l, tab));
    match (above, below) {
        (Some(a), Some(b)) => a.min(b),
        _ => 0,
    }
}

fn raw_indent(text: &Rope, line: usize, tab: usize) -> Option<usize> {
    let mut col = 0;
    for c in text.line(line).chars().take_while(|&c| c != '\n') {
        match c {
            ' ' => col += 1,
            '\t' => col += char_width('\t', tab, col),
            _ => return Some(col),
        }
    }
    None
}

/// In a visual mode: the selection of each cursor on the row.
fn draw_selections(ctx: &ViewCtx<'_>, surface: &mut Surface, row: Row) {
    let Mode::Visual(kind) = ctx.editor.mode else {
        return;
    };
    let tab = ctx.doc.effective_tab_width(&ctx.editor.config.options);
    for cursor in ctx.view.cursors.iter() {
        for span in selection_spans(ctx.text, cursor, kind, tab) {
            draw_selection(ctx, surface, row, span);
        }
    }
}

/// Style the part of `span` that is on the row. An empty line inside the
/// span gets one styled cell, so a linewise selection shows on it.
fn draw_selection(ctx: &ViewCtx<'_>, surface: &mut Surface, row: Row, span: Span) {
    let style = ctx.editor.config.theme.selection;
    let line = line_bounds(ctx.text, row.line);
    let (start, end) = (span.start.max(line.start), span.end.min(line.end));
    if start < end {
        style_span(ctx, surface, row, (start, end), style);
    } else if span.start <= line.start && span.end > line.end && row.left == 0 {
        let first_cell = row.cells.split_left(1).0;
        surface.set_style(first_cell, style);
    }
}

/// Highlight the matches of the search that the screen shows.
fn draw_search_matches(ctx: &ViewCtx<'_>, surface: &mut Surface, row: Row) {
    let Some(pattern) = ctx.editor.shown_search() else {
        return;
    };
    let style = ctx.editor.config.theme.search_match;
    for span in matches_in_line(ctx.text, row.line, pattern) {
        style_span(ctx, surface, row, span, style);
    }
}

/// Draw the cursors other than the primary one that are on the row.
fn draw_secondary_cursors(ctx: &ViewCtx<'_>, surface: &mut Surface, row: Row) {
    let primary = ctx.view.cursors.primary_index();
    let style = ctx.editor.config.theme.secondary_cursor;
    for (i, cursor) in ctx.view.cursors.iter().enumerate() {
        let pos = cursor.pos.min(ctx.text.len_chars());
        if i != primary && ctx.text.char_to_line(pos) == row.line {
            style_span(ctx, surface, row, (pos, pos + 1), style);
        }
    }
}

/// Give the chars `start..end` of the row's line the style `style`, if visible.
fn style_span(
    ctx: &ViewCtx<'_>,
    surface: &mut Surface,
    row: Row,
    (start, end): (usize, usize),
    style: Style,
) {
    let line_start = ctx.text.line_to_char(row.line);
    let line_len = line_len_no_eol(ctx.text, row.line);
    let s = (start - line_start).min(line_len);
    let e = (end - line_start).min(line_len);
    for (vis_from, vis_to) in ctx.visual_line(row.line).spans(s, e) {
        let from = vis_from.max(row.left) - row.left;
        let to = vis_to
            .saturating_sub(row.left)
            .min(usize::from(row.cells.w));
        if to > from {
            let (x, w) = (
                u16::try_from(from).unwrap_or(0),
                u16::try_from(to - from).unwrap_or(0),
            );
            surface.set_style(Rect::new(row.cells.x + x, row.cells.y, w, 1), style);
        }
    }
}

/// The syntax highlights of `lines`, with the theme style of each scope.
/// A help document gets the `|tag|` links on top.
fn syntax_styles(editor: &Editor, doc: &Document, lines: Range<usize>) -> Vec<StyledRange> {
    let theme = &editor.config.theme;
    let mut out = styled_ranges(doc.syntax.as_ref(), &doc.text, lines.clone(), theme);
    if doc.help.is_some() {
        out.extend(help_links(
            &doc.text,
            lines,
            theme.get("markup.link").add(Modifiers::UNDERLINE),
        ));
    }
    out
}

/// The `|tag|` links on `lines` of a help document, with `style`.
fn help_links(text: &Rope, lines: Range<usize>, style: Style) -> Vec<StyledRange> {
    let end = lines.end.min(text.len_lines());
    (lines.start..end)
        .flat_map(|line| {
            let first = text.line_to_char(line);
            let row = text.line(line).to_string();
            crate::help::link_spans(&row)
                .into_iter()
                .map(move |(s, e)| (first + s, first + e, style))
        })
        .collect()
}

/// Paint the syntax spans that touch the row, each clipped to the line.
fn draw_syntax(ctx: &ViewCtx<'_>, surface: &mut Surface, row: Row) {
    let line = line_bounds(ctx.text, row.line);
    for &(s, e, style) in &ctx.highlights {
        if s < line.end && e > line.start && style != Style::new() {
            let span = (s.max(line.start), e.min(line.end));
            style_span(ctx, surface, row, span, style);
        }
    }
}

/// The theme style for a diagnostic severity.
pub fn severity_style(theme: &crate::ui::theme::Theme, severity: Severity) -> Style {
    match severity {
        Severity::Error => theme.diagnostic_error,
        Severity::Warning => theme.diagnostic_warning,
        Severity::Info | Severity::Hint => theme.diagnostic_info,
    }
}

/// Draw the text of the row. Return true if live `:s` preview edits were
/// drawn on its line.
fn draw_line(ctx: &ViewCtx<'_>, surface: &mut Surface, row: Row) -> bool {
    if ctx.focused
        && !ctx.editor.sub_preview.is_empty()
        && let Some(segments) = preview_segments(ctx, row.line)
    {
        draw_segments(ctx, surface, &segments, row);
        return true;
    }
    let end_col = draw_segments(ctx, surface, &line_segments(ctx, row.line), row);
    if ctx.editor.config.options.show_whitespace
        && ctx.text.line(row.line).chars().last() == Some('\n')
        && let Some(x) = row.x_of(end_col)
    {
        let style = ctx.editor.config.theme.whitespace;
        surface.set_str(x, row.cells.y, "⏎", style, row.cells.right());
    }
    false
}

/// Build real-text and virtual inlay-hint segments for `line`.
fn line_segments(ctx: &ViewCtx<'_>, line: usize) -> Vec<Segment> {
    let line_start = ctx.text.line_to_char(line);
    let visual = ctx.visual_line(line);
    if !visual.has_hints() {
        return vec![Segment::plain(ctx.text, line_bounds(ctx.text, line))];
    }
    let hint_style = ctx.editor.config.theme.inlay_hint;
    visual
        .pieces()
        .into_iter()
        .map(|piece| match piece {
            LinePiece::Text {
                char_start,
                char_end,
                ..
            } => Segment::plain(ctx.text, line_start + char_start..line_start + char_end),
            LinePiece::Hint { text, .. } => Segment {
                text,
                style: hint_style,
                is_virtual: true,
            },
        })
        .collect()
}

/// Build `(text, style)` pieces for `line` with planned `:s` edits applied in memory.
fn preview_segments(ctx: &ViewCtx<'_>, line: usize) -> Option<Vec<Segment>> {
    let Range { start, end } = line_bounds(ctx.text, line);
    let line_edits: Vec<_> = ctx
        .editor
        .sub_preview
        .iter()
        .filter(|e| e.start >= start && e.start <= end)
        .collect();
    if line_edits.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    let mut at = start;
    let style = ctx.editor.config.theme.preview;
    for edit in line_edits {
        let (s, e) = (edit.start.max(at).min(end), edit.end.min(end));
        if s > at {
            out.push(Segment::plain(ctx.text, at..s));
        }
        let rep = edit.text.as_deref().unwrap_or("").replace('\n', "⏎");
        if !rep.is_empty() {
            out.push(Segment::real(rep, style));
        }
        at = e;
    }
    if at < end {
        out.push(Segment::plain(ctx.text, at..end));
    }
    Some(out)
}

/// Draw styled text segments by extended grapheme cluster. Return the
/// display column after the last cluster drawn.
fn draw_segments(
    ctx: &ViewCtx<'_>,
    surface: &mut Surface,
    segments: &[Segment],
    row: Row,
) -> usize {
    let opts = &ctx.editor.config.options;
    let tab = ctx.doc.effective_tab_width(opts);
    let ws_style = ctx.editor.config.theme.whitespace;
    let (y, right) = (row.cells.y, row.cells.right());
    let mut col = 0usize;
    let mut x = row.cells.x;
    for seg in segments {
        let show_ws = opts.show_whitespace && !seg.is_virtual;
        for g in seg.text.graphemes(true) {
            let w = grapheme_width(g, tab, col);
            if col + w > row.left {
                if col < row.left {
                    let pad = " ".repeat(col + w - row.left);
                    x = surface.set_str(x, y, &pad, seg.style, right);
                } else if g.chars().count() == 1 {
                    let c = g.chars().next().unwrap_or(' ');
                    let (shown, st) = cell_text(c, w, show_ws, ws_style);
                    x = surface.set_str(x, y, &shown, seg.style.patch(st), right);
                } else {
                    let wu = u16::try_from(w).unwrap_or(1);
                    x = surface.set_grapheme(x, y, g, wu, seg.style, right);
                }
            }
            col += w;
            if x >= right {
                return col;
            }
        }
    }
    col
}

/// The text and style that show `c` in `w` cells.
fn cell_text(c: char, w: usize, show_ws: bool, ws_style: Style) -> (String, Style) {
    match c {
        ' ' if show_ws => ("·".to_string(), ws_style),
        '\t' if show_ws => (format!("→{}", " ".repeat(w.saturating_sub(1))), ws_style),
        '\t' => (" ".repeat(w), Style::new()),
        '\u{7f}' => ("^?".to_string(), Style::new()),
        c if u32::from(c) < 0x20 => (
            format!("^{}", char::from_u32(u32::from(c) + 0x40).unwrap_or('?')),
            Style::new(),
        ),
        c if c.is_control() => ("^?".to_string(), Style::new()),
        c => (c.to_string(), Style::new()),
    }
}

/// The screen cell of the primary cursor, if it is inside `body`.
fn cursor_cell(ctx: &ViewCtx<'_>, primary: usize) -> Option<(u16, u16)> {
    let at = char_to_pos(ctx.text, primary);
    let y = u16::try_from(at.line.checked_sub(ctx.view.top_line)?).ok()?;
    if y >= ctx.body.h {
        return None;
    }
    let row = ctx.row(y, at.line, ctx.view.left_col);
    let x = row.x_of(ctx.visual_line(at.line).col_of(at.col))?;
    Some((x, row.cells.y))
}
