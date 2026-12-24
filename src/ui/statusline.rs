//! The status line: the last row of a view, built from `Options::statusline`.
//!
//! ```text
//!  NOR  main.rs [+] main               ●1 ▲2 [1/4] rust 12:5 40%
//! └────────── left ──────────┘         └───────── right ─────────┘
//! ```
//!
//! Each `StatusSegment` renders as one or more styled spans separated by
//! single spaces, so no powerline or Nerd Font glyphs are needed.

use super::style::Style;
use super::surface::Surface;
use crate::config::options::StatusSegment;
use crate::core::editorconfig::Charset;
use crate::core::line_ending::LineEnding;
use crate::core::position::{char_to_pos, last_line};
use crate::core::search::matches_in_line;
use crate::editor::Editor;
use crate::editor::document::Document;
use crate::editor::lsp_state::Severity;
use crate::editor::mode::Mode;
use crate::editor::view::View;

/// One styled text run in the status line.
type Part = (String, Style);

/// Draw the status line of `view` in the last row of its area.
pub fn render(editor: &Editor, view: &View, doc: &Document, surface: &mut Surface, focused: bool) {
    let theme = &editor.config.theme;
    let row = view.area.split_bottom(1).1;
    if row.is_empty() {
        return;
    }
    let base = if focused {
        theme.status_text
    } else {
        theme.status_inactive
    };
    surface.fill(row, base);
    let line = StatusLine {
        editor,
        view,
        doc,
        base,
        focused,
    };
    let layout = &editor.config.options.statusline;
    let left = line.group(&layout.left, true);
    let center = line.group(&layout.center, false);
    let right = line.group(&layout.right, false);

    let left_end = draw_parts(surface, row.x, row.y, &left, row.right());
    let right_w = parts_width(&right).saturating_add(1);
    let right_x = row.right().saturating_sub(right_w);
    if !right.is_empty() && right_x >= left_end {
        draw_parts(surface, right_x, row.y, &right, row.right());
    }
    if !center.is_empty() {
        let cw = parts_width(&center);
        let cx = row.x + row.w.saturating_sub(cw) / 2;
        if cx > left_end && cx.saturating_add(cw) < right_x {
            draw_parts(surface, cx, row.y, &center, right_x);
        }
    }
}

/// What the segments of one status line show.
struct StatusLine<'a> {
    editor: &'a Editor,
    view: &'a View,
    doc: &'a Document,
    /// The style of a segment with no color of its own.
    base: Style,
    focused: bool,
}

impl StatusLine<'_> {
    /// Build the styled spans for one group (left, center, or right).
    fn group(&self, segments: &[StatusSegment], is_left: bool) -> Vec<Part> {
        let mut parts: Vec<Part> = Vec::new();
        for &segment in segments {
            let new = self.segment(segment);
            if new.is_empty() {
                continue;
            }
            // The mode label has its own padding.
            if segment != StatusSegment::Mode && (is_left || !parts.is_empty()) {
                parts.push((" ".to_string(), self.base));
            }
            parts.extend(new);
        }
        parts
    }

    /// Render a single `StatusSegment` into zero or more styled parts.
    fn segment(&self, segment: StatusSegment) -> Vec<Part> {
        let (editor, view, doc) = (self.editor, self.view, self.doc);
        let one = |s: String| vec![(s, self.base)];
        match segment {
            StatusSegment::Mode if self.focused => {
                vec![(format!(" {} ", editor.mode.label()), mode_style(editor))]
            }
            StatusSegment::FileName => one(doc.display_name()),
            StatusSegment::Modified if doc.is_modified() => one("[+]".to_string()),
            StatusSegment::ReadOnly if doc.read_only => one("[RO]".to_string()),
            StatusSegment::GitBranch => doc.git_branch.clone().map_or_default(one),
            StatusSegment::Diagnostics => diagnostics_parts(editor, doc, self.base),
            StatusSegment::LspStatus => lsp_status_parts(editor, doc, self.base),
            StatusSegment::Cursors if view.cursors.len() > 1 => {
                one(format!("{} cursors", view.cursors.len()))
            }
            StatusSegment::Recording if self.focused => editor
                .recording
                .as_ref()
                .map_or_default(|(reg, _)| one(format!("recording @{reg}"))),
            StatusSegment::Search => search_count(editor, view, doc).map_or_default(one),
            StatusSegment::Position => one(position_text(doc, view)),
            StatusSegment::Percent => one(percent_text(doc, view)),
            StatusSegment::FileType => file_type(doc).map_or_default(|ft| one(ft.to_string())),
            StatusSegment::LineEnding => one(line_ending_label(editor, doc).to_string()),
            StatusSegment::Encoding => one(encoding_label(editor, doc).to_string()),
            StatusSegment::Spacer => one(" ".to_string()),
            _ => Vec::new(),
        }
    }
}

fn line_ending_label(editor: &Editor, doc: &Document) -> &'static str {
    match doc.effective_line_ending(editor.config.options.editorconfig) {
        LineEnding::Lf => "LF",
        LineEnding::Crlf => "CRLF",
        LineEnding::Cr => "CR",
    }
}

fn encoding_label(editor: &Editor, doc: &Document) -> &'static str {
    match doc.effective_charset(editor.config.options.editorconfig) {
        Some(Charset::Utf8Bom) => "UTF-8 BOM",
        _ => "UTF-8",
    }
}

/// The frames of the spinner. `App::tick` shows the next one every
/// `SPINNER_MS`.
pub const SPINNER: &[char] = &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

/// How long a frame of the spinner shows, in milliseconds.
pub const SPINNER_MS: u64 = 80;

fn lsp_status_parts(editor: &Editor, doc: &Document, base: Style) -> Vec<Part> {
    let activity = &editor.lsp_activity;
    if activity.is_busy() {
        let spin = SPINNER[activity.frame % SPINNER.len()];
        let style = base.patch(editor.config.theme.diagnostic_info);
        return vec![(spin.to_string(), style)];
    }
    if doc.lsp.is_some() {
        return vec![("LSP".to_string(), base)];
    }
    Vec::new()
}

fn diagnostics_parts(editor: &Editor, doc: &Document, base: Style) -> Vec<Part> {
    let mut errors = 0usize;
    let mut warnings = 0usize;
    for d in &doc.diagnostics {
        match d.severity {
            Severity::Error => errors += 1,
            Severity::Warning => warnings += 1,
            Severity::Info | Severity::Hint => {}
        }
    }
    let theme = &editor.config.theme;
    let mut out = Vec::new();
    if errors > 0 {
        out.push((format!("●{errors}"), base.patch(theme.diagnostic_error)));
    }
    if warnings > 0 {
        if !out.is_empty() {
            out.push((" ".to_string(), base));
        }
        out.push((format!("▲{warnings}"), base.patch(theme.diagnostic_warning)));
    }
    out
}

/// `[current/total]` for the search whose matches the screen shows.
fn search_count(editor: &Editor, view: &View, doc: &Document) -> Option<String> {
    let pattern = editor.shown_search()?;
    let pos = view.cursors.primary().pos.min(doc.text.len_chars());
    let mut total = 0usize;
    let mut current = 0usize;
    for line in 0..=last_line(&doc.text) {
        for (start, end) in matches_in_line(&doc.text, line, pattern) {
            total += 1;
            if pos >= start && pos < end.max(start + 1) {
                current = total;
            }
        }
    }
    (total > 0).then(|| format!("[{current}/{total}]"))
}

/// The language of `doc`. A help page shows none: its language is
/// always `markdown`.
fn file_type(doc: &Document) -> Option<&'static str> {
    if doc.help.is_some() {
        None
    } else {
        doc.language()
    }
}

fn position_text(doc: &Document, view: &View) -> String {
    let at = char_to_pos(&doc.text, view.cursors.primary().pos);
    format!("{}:{}", at.line + 1, at.col + 1)
}

fn percent_text(doc: &Document, view: &View) -> String {
    let text = &doc.text;
    let pos = view.cursors.primary().pos.min(text.len_chars());
    let line = text.char_to_line(pos);
    let percent = (line + 1) * 100 / (last_line(text) + 1);
    format!("{percent}%")
}

fn mode_style(editor: &Editor) -> Style {
    let theme = &editor.config.theme;
    match editor.mode {
        Mode::Normal => theme.status_normal,
        Mode::Insert => theme.status_insert,
        Mode::Command => theme.status_command,
        Mode::Visual(_) => theme.status_visual,
        Mode::Replace => theme.status_replace,
    }
}

fn parts_width(parts: &[Part]) -> u16 {
    let n: usize = parts.iter().map(|(s, _)| s.chars().count()).sum();
    u16::try_from(n).unwrap_or(u16::MAX)
}

fn draw_parts(surface: &mut Surface, mut x: u16, y: u16, parts: &[Part], max_x: u16) -> u16 {
    for (text, style) in parts {
        if x >= max_x {
            break;
        }
        x = surface.set_str(x, y, text, *style, max_x);
    }
    x
}
