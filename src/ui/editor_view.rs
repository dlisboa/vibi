//! Draw one view: the gutter, the text lines, decorations and the status line.
//!
//! Each text line is drawn from its first visible display column (`View::left_col`),
//! or wrapped across screen rows when `Options::soft_wrap` is on. A tab becomes
//! spaces up to the next tab stop (or `→` with `show_whitespace`), and a control
//! char becomes `^X`, matching `core::width`.

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

use super::style::{Modifiers, Style};
use super::surface::Surface;
use super::{gutter, statusline};
use crate::config::options::InlineDiagnostics;
use crate::core::grapheme::grapheme_width;
use crate::core::motion::bracket_match;
use crate::core::position::{last_line, line_end_char, line_len_no_eol};
use crate::core::rect::Rect;
use crate::core::search::matches_in_line;
use crate::core::selection::{Span, selection_spans};
use crate::core::width::char_width;
use crate::editor::Editor;
use crate::editor::document::Document;
use crate::editor::inlay::{
    LinePiece, hints_on_line, line_layout, visual_col_at, visual_line_width, visual_spans,
};
use crate::editor::lsp_state::{InlayHint, Severity};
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
        show_inlay: editor.inlay_hints_active(),
    };
    let cursor = if opts.soft_wrap && body.w > 0 {
        render_wrapped(&ctx, surface, primary)
    } else {
        for row in 0..text_area.h {
            let line = view.top_line + usize::from(row);
            draw_screen_row(&ctx, surface, row, line, view.left_col, true);
        }
        cursor_cell(&ctx)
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
    highlights: Vec<(usize, usize, Style)>,
    text: &'a Rope,
    text_area: Rect,
    gutter: Rect,
    body: Rect,
    cursor_line: usize,
    /// Matching bracket positions `(cursor, partner)` when `match_brackets` is on.
    bracket_pair: Option<(usize, usize)>,
    focused: bool,
    show_inlay: bool,
}

impl<'a> ViewCtx<'a> {
    fn line_hints(&self, line: usize) -> &'a [InlayHint] {
        if self.show_inlay {
            hints_on_line(self.text, line, &self.doc.inlay_hints)
        } else {
            &[]
        }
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
}

/// Draw lines with `soft_wrap` on and return the primary cursor screen cell.
fn render_wrapped(ctx: &ViewCtx<'_>, surface: &mut Surface, primary: usize) -> Option<(u16, u16)> {
    let tab = ctx.doc.effective_tab_width(&ctx.editor.config.options);
    let body_w = usize::from(ctx.body.w).max(1);
    let last = last_line(ctx.text);
    let p_line = ctx.text.char_to_line(primary);
    let p_col = visual_col_at(
        ctx.text,
        p_line,
        primary - ctx.text.line_to_char(p_line),
        ctx.line_hints(p_line),
        tab,
    );
    let (mut screen_row, mut line, mut cursor) = (0u16, ctx.view.top_line, None);
    while screen_row < ctx.text_area.h {
        if line > last {
            let y = ctx.text_area.y + screen_row;
            surface.set_str(
                ctx.gutter.x,
                y,
                "~",
                ctx.editor.config.theme.tilde,
                ctx.body.right(),
            );
            screen_row += 1;
            continue;
        }
        let line_w = visual_line_width(ctx.text, line, ctx.line_hints(line), tab);
        for sub in 0..line_w.max(1).div_ceil(body_w) {
            if screen_row >= ctx.text_area.h {
                break;
            }
            let start_col = sub * body_w;
            draw_screen_row(ctx, surface, screen_row, line, start_col, sub == 0);
            if line == p_line && p_col >= start_col && p_col < start_col + body_w {
                let x = ctx.body.x + u16::try_from(p_col - start_col).unwrap_or(0);
                cursor = Some((x, ctx.text_area.y + screen_row));
            }
            screen_row += 1;
        }
        line += 1;
    }
    cursor
}

/// Draw one screen row for `line`, starting at display column `start_col`.
fn draw_screen_row(
    ctx: &ViewCtx<'_>,
    surface: &mut Surface,
    row: u16,
    line: usize,
    start_col: usize,
    first_subrow: bool,
) {
    let theme = &ctx.editor.config.theme;
    let opts = &ctx.editor.config.options;
    let y = ctx.text_area.y + row;
    let body_row = Rect::new(ctx.body.x, y, ctx.body.w, 1);
    if line > last_line(ctx.text) {
        // The `~` is in the first column of the window, as in Vim.
        surface.set_str(ctx.gutter.x, y, "~", theme.tilde, ctx.body.right());
        return;
    }
    if first_subrow {
        gutter::render(
            surface,
            ctx.doc,
            opts,
            theme,
            ctx.gutter,
            y,
            line,
            ctx.cursor_line,
        );
    }
    let has_sub = draw_line(ctx, surface, line, body_row, start_col);
    // Windows without the focus are not dimmed: the status line shows the focus.
    if !has_sub {
        draw_syntax(ctx, surface, body_row, line, start_col);
    }
    draw_decorations(ctx, surface, body_row, y, line, start_col);
}

/// Apply cursorline, colorcolumn, indent guides, brackets, selections and search.
fn draw_decorations(
    ctx: &ViewCtx<'_>,
    surface: &mut Surface,
    body_row: Rect,
    y: u16,
    line: usize,
    start_col: usize,
) {
    let theme = &ctx.editor.config.theme;
    let opts = &ctx.editor.config.options;
    if opts.indent_guides {
        draw_indent_guides(ctx, surface, body_row, line, start_col);
    }
    if let Some(cc) = opts.colorcolumn
        && cc > 0
        && let Some(dx) = (cc - 1).checked_sub(start_col)
        && dx < usize::from(body_row.w)
    {
        let x = body_row.x + u16::try_from(dx).unwrap_or(0);
        surface.set_style(Rect::new(x, y, 1, 1), theme.colorcolumn);
    }
    if ctx.focused && opts.cursorline && line == ctx.cursor_line {
        surface.set_style(
            Rect::new(ctx.text_area.x, y, ctx.text_area.w, 1),
            theme.cursorline,
        );
    }
    draw_bracket_pair(ctx, surface, body_row, line, start_col);
    if ctx.focused {
        draw_selections(ctx, surface, body_row, line, start_col);
        draw_secondary_cursors(ctx, surface, body_row, line, start_col);
    }
    draw_search_matches(ctx, surface, body_row, line, start_col);
    draw_diagnostic_undercurl(ctx, surface, body_row, line, start_col);
    draw_inline_diagnostic(ctx, surface, body_row, line, start_col);
}

/// Apply `UNDERCURL` with severity underline color to diagnostics on `line`.
fn draw_diagnostic_undercurl(
    ctx: &ViewCtx<'_>,
    surface: &mut Surface,
    row: Rect,
    line: usize,
    start_col: usize,
) {
    let line_start = ctx.text.line_to_char(line);
    let line_end = line_end_char(ctx.text, line);
    let theme = &ctx.editor.config.theme;
    for diag in &ctx.doc.diagnostics {
        let (s, e) = (diag.range.0.max(line_start), diag.range.1.min(line_end));
        if s >= line_end || diag.range.1 <= line_start {
            continue;
        }
        let end = e.max(s + 1).min(line_end);
        if s < end {
            let mut style = Style::new().add(Modifiers::UNDERCURL);
            style.underline_color = severity_style(theme, diag.severity).fg;
            style_span(ctx, surface, row, (s, end), start_col, style);
        }
    }
}

/// Draw truncated `■ message` at the end of `line` according to `inline_diagnostics`.
fn draw_inline_diagnostic(
    ctx: &ViewCtx<'_>,
    surface: &mut Surface,
    row: Rect,
    line: usize,
    start_col: usize,
) {
    let show = match ctx.editor.config.options.inline_diagnostics {
        InlineDiagnostics::Off => false,
        InlineDiagnostics::CursorLine => ctx.focused && line == ctx.cursor_line,
        InlineDiagnostics::All => true,
    };
    if !show {
        return;
    }
    let worst = ctx
        .doc
        .diagnostics
        .iter()
        .filter(|d| ctx.text.char_to_line(d.range.0.min(ctx.text.len_chars())) == line)
        .min_by_key(|d| d.severity);
    let Some(diag) = worst else {
        return;
    };
    let tab = ctx.doc.effective_tab_width(&ctx.editor.config.options);
    let end_col = visual_line_width(ctx.text, line, ctx.line_hints(line), tab) + 2;
    let Some(dx) = end_col.checked_sub(start_col) else {
        return;
    };
    let x = row.x.saturating_add(u16::try_from(dx).unwrap_or(u16::MAX));
    if x + 3 >= row.right() {
        return;
    }
    let msg = diag.message.lines().next().unwrap_or("");
    let text = format!("■ {msg}");
    let style = severity_style(&ctx.editor.config.theme, diag.severity);
    let bg_style = if ctx.focused && ctx.editor.config.options.cursorline && line == ctx.cursor_line
    {
        style.patch(ctx.editor.config.theme.cursorline)
    } else {
        style
    };
    surface.set_str(x, row.y, &text, bg_style, row.right());
}

/// Highlight the cursor's bracket and its match when either falls on `line`.
fn draw_bracket_pair(
    ctx: &ViewCtx<'_>,
    surface: &mut Surface,
    body_row: Rect,
    line: usize,
    start_col: usize,
) {
    let Some((a, b)) = ctx.bracket_pair else {
        return;
    };
    let style = ctx.editor.config.theme.match_bracket;
    for pos in [a, b] {
        if ctx.text.char_to_line(pos) == line {
            style_span(ctx, surface, body_row, (pos, pos + 1), start_col, style);
        }
    }
}

/// Draw `│` indent guides inside leading whitespace at multiples of the
/// document's indent width.
fn draw_indent_guides(
    ctx: &ViewCtx<'_>,
    surface: &mut Surface,
    row: Rect,
    line: usize,
    start_col: usize,
) {
    let opts = &ctx.editor.config.options;
    let tab = ctx.doc.effective_tab_width(opts);
    let step = ctx.doc.effective_indent_width(opts);
    let indent = leading_indent(ctx.text, line, tab);
    let style = ctx.editor.config.theme.indent_guide;
    let mut col = 0;
    while col < indent {
        if col >= start_col && col - start_col < usize::from(row.w) {
            let x = row.x + u16::try_from(col - start_col).unwrap_or(0);
            surface.set_str(x, row.y, "│", style, row.right());
        }
        col += step;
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

/// In a visual mode: the selection of each cursor on `line`.
fn draw_selections(
    ctx: &ViewCtx<'_>,
    surface: &mut Surface,
    row: Rect,
    line: usize,
    start_col: usize,
) {
    let Mode::Visual(kind) = ctx.editor.mode else {
        return;
    };
    let tab = ctx.doc.effective_tab_width(&ctx.editor.config.options);
    for cursor in ctx.view.cursors.iter() {
        for span in selection_spans(ctx.text, cursor, kind, tab) {
            style_line_part(
                ctx,
                surface,
                row,
                line,
                span,
                start_col,
                ctx.editor.config.theme.selection,
            );
        }
    }
}

/// The matches of the search preview, or of the last search while `hlsearch` is on.
fn draw_search_matches(
    ctx: &ViewCtx<'_>,
    surface: &mut Surface,
    row: Rect,
    line: usize,
    start_col: usize,
) {
    let editor = ctx.editor;
    let last = editor
        .search
        .as_ref()
        .filter(|_| editor.hlsearch)
        .map(|s| &s.pattern);
    if let Some(pattern) = editor.search_preview.as_ref().or(last) {
        for (start, end) in matches_in_line(ctx.text, line, pattern) {
            style_span(
                ctx,
                surface,
                row,
                (start, end),
                start_col,
                editor.config.theme.search_match,
            );
        }
    }
}

/// Draw the cursors other than the primary one that are on `line`.
fn draw_secondary_cursors(
    ctx: &ViewCtx<'_>,
    surface: &mut Surface,
    row: Rect,
    line: usize,
    start_col: usize,
) {
    let primary = ctx.view.cursors.primary_index();
    for (i, cursor) in ctx.view.cursors.iter().enumerate() {
        let pos = cursor.pos.min(ctx.text.len_chars());
        if i != primary && ctx.text.char_to_line(pos) == line {
            style_span(
                ctx,
                surface,
                row,
                (pos, pos + 1),
                start_col,
                ctx.editor.config.theme.secondary_cursor,
            );
        }
    }
}

/// Style the part of `span` that is on `line`. An empty line inside the
/// span gets one styled cell, so a linewise selection shows on it.
fn style_line_part(
    ctx: &ViewCtx<'_>,
    surface: &mut Surface,
    row: Rect,
    line: usize,
    span: Span,
    start_col: usize,
    style: Style,
) {
    let line_start = ctx.text.line_to_char(line);
    let line_end = line_end_char(ctx.text, line);
    let (start, end) = (span.start.max(line_start), span.end.min(line_end));
    if start < end {
        style_span(ctx, surface, row, (start, end), start_col, style);
    } else if span.start <= line_start && span.end > line_end && start_col == 0 {
        surface.set_style(Rect::new(row.x, row.y, 1.min(row.w), 1), style);
    }
}

/// Give the chars `start..end` of the row's line the style `style`, if visible.
fn style_span(
    ctx: &ViewCtx<'_>,
    surface: &mut Surface,
    row: Rect,
    (start, end): (usize, usize),
    left: usize,
    style: Style,
) {
    let tab = ctx.doc.effective_tab_width(&ctx.editor.config.options);
    let line = ctx.text.char_to_line(start);
    let line_start = ctx.text.line_to_char(line);
    let line_len = line_len_no_eol(ctx.text, line);
    let s = (start - line_start).min(line_len);
    let e = (end - line_start).min(line_len);
    for (vis_from, vis_to) in visual_spans(ctx.text, line, s, e, ctx.line_hints(line), tab) {
        let from = vis_from.max(left) - left;
        let to = vis_to.saturating_sub(left).min(usize::from(row.w));
        if to > from {
            let (x, w) = (
                u16::try_from(from).unwrap_or(0),
                u16::try_from(to - from).unwrap_or(0),
            );
            surface.set_style(Rect::new(row.x + x, row.y, w, 1), style);
        }
    }
}

/// The syntax highlights of `lines`, with the theme style of each scope.
/// A help document gets the `|tag|` links on top.
fn syntax_styles(
    editor: &Editor,
    doc: &Document,
    lines: std::ops::Range<usize>,
) -> Vec<(usize, usize, Style)> {
    let theme = &editor.config.theme;
    let mut out = Vec::new();
    if let Some(syntax) = &doc.syntax {
        let style =
            |h: crate::syntax::Highlight| (h.start, h.end, theme.get(syntax.scope(h.capture)));
        out.extend(
            syntax
                .highlights(&doc.text, lines.clone())
                .into_iter()
                .map(style),
        );
    }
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
fn help_links(
    text: &Rope,
    lines: std::ops::Range<usize>,
    style: Style,
) -> Vec<(usize, usize, Style)> {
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

/// Paint the syntax spans that touch `line`, each clipped to the line.
fn draw_syntax(ctx: &ViewCtx<'_>, surface: &mut Surface, row: Rect, line: usize, start_col: usize) {
    let (start, end) = (ctx.text.line_to_char(line), line_end_char(ctx.text, line));
    for &(s, e, style) in &ctx.highlights {
        if s < end && e > start && style != Style::new() {
            style_span(
                ctx,
                surface,
                row,
                (s.max(start), e.min(end)),
                start_col,
                style,
            );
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

/// Draw the text of `line` into the one-row rect `row`, from display column
/// `left_col`. Return true if live `:s` preview edits were drawn on this line.
fn draw_line(
    ctx: &ViewCtx<'_>,
    surface: &mut Surface,
    line: usize,
    row: Rect,
    left_col: usize,
) -> bool {
    if ctx.focused
        && !ctx.editor.sub_preview.is_empty()
        && let Some(segments) = preview_segments(ctx, line)
    {
        draw_segments(ctx, surface, &segments, row, left_col);
        return true;
    }
    let segs = line_segments(ctx, line);
    let col = draw_segments(ctx, surface, &segs, row, left_col);
    let opts = &ctx.editor.config.options;
    if opts.show_whitespace && col >= left_col && ctx.text.line(line).chars().last() == Some('\n') {
        let dx = u16::try_from(col - left_col).unwrap_or(u16::MAX);
        if row.x.saturating_add(dx) < row.right() {
            surface.set_str(
                row.x + dx,
                row.y,
                "⏎",
                ctx.editor.config.theme.whitespace,
                row.right(),
            );
        }
    }
    false
}

/// Build real-text and virtual inlay-hint segments for `line`.
fn line_segments(ctx: &ViewCtx<'_>, line: usize) -> Vec<Segment> {
    let line_start = ctx.text.line_to_char(line);
    let line_hints = ctx.line_hints(line);
    if line_hints.is_empty() {
        let len = line_len_no_eol(ctx.text, line);
        return vec![Segment {
            text: ctx.text.slice(line_start..line_start + len).to_string(),
            style: Style::new(),
            is_virtual: false,
        }];
    }
    let hint_style = ctx.editor.config.theme.inlay_hint;
    let tab = ctx.doc.effective_tab_width(&ctx.editor.config.options);
    line_layout(ctx.text, line, line_hints, tab)
        .into_iter()
        .map(|piece| match piece {
            LinePiece::Text {
                char_start,
                char_end,
                ..
            } => Segment {
                text: ctx
                    .text
                    .slice(line_start + char_start..line_start + char_end)
                    .to_string(),
                style: Style::new(),
                is_virtual: false,
            },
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
    let start = ctx.text.line_to_char(line);
    let end = line_end_char(ctx.text, line);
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
            out.push(Segment::real(
                ctx.text.slice(at..s).to_string(),
                Style::new(),
            ));
        }
        let rep = edit.text.as_deref().unwrap_or("").replace('\n', "⏎");
        if !rep.is_empty() {
            out.push(Segment::real(rep, style));
        }
        at = e;
    }
    if at < end {
        out.push(Segment::real(
            ctx.text.slice(at..end).to_string(),
            Style::new(),
        ));
    }
    Some(out)
}

/// Draw styled text segments by extended grapheme cluster starting at `left_col`.
fn draw_segments(
    ctx: &ViewCtx<'_>,
    surface: &mut Surface,
    segments: &[Segment],
    row: Rect,
    left_col: usize,
) -> usize {
    let opts = &ctx.editor.config.options;
    let tab = ctx.doc.effective_tab_width(opts);
    let ws_style = ctx.editor.config.theme.whitespace;
    let mut col = 0usize;
    let mut x = row.x;
    for seg in segments {
        let show_ws = opts.show_whitespace && !seg.is_virtual;
        for g in seg.text.graphemes(true) {
            let w = grapheme_width(g, tab, col);
            if col + w > left_col {
                if col < left_col {
                    let pad = " ".repeat(col + w - left_col);
                    x = surface.set_str(x, row.y, &pad, seg.style, row.right());
                } else if g.chars().count() == 1 {
                    let c = g.chars().next().unwrap_or(' ');
                    let (shown, st) = cell_text(c, w, show_ws, ws_style);
                    x = surface.set_str(x, row.y, &shown, seg.style.patch(st), row.right());
                } else {
                    let wu = u16::try_from(w).unwrap_or(1);
                    x = surface.set_grapheme(x, row.y, g, wu, seg.style, row.right());
                }
            }
            col += w;
            if x >= row.right() {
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
fn cursor_cell(ctx: &ViewCtx<'_>) -> Option<(u16, u16)> {
    let tab = ctx.doc.effective_tab_width(&ctx.editor.config.options);
    let pos = ctx.view.cursors.primary().pos.min(ctx.text.len_chars());
    let line = ctx.text.char_to_line(pos);
    let col = visual_col_at(
        ctx.text,
        line,
        pos - ctx.text.line_to_char(line),
        ctx.line_hints(line),
        tab,
    );
    let row = line.checked_sub(ctx.view.top_line)?;
    let x = col.checked_sub(ctx.view.left_col)?;
    if row >= usize::from(ctx.body.h) || x >= usize::from(ctx.body.w) {
        return None;
    }
    Some((
        ctx.body.x + u16::try_from(x).ok()?,
        ctx.body.y + u16::try_from(row).ok()?,
    ))
}
