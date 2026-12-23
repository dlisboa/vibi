//! Line layout with inline LSP inlay hints.
//!
//! A line with inlay hints mixes real buffer text and virtual hint text.
//! All visual column math (rendering, cursor alignment, horizontal
//! scrolling, soft-wrap and mouse clicks) uses these helpers so that
//! screen cells and buffer positions stay in sync.

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

use super::lsp_state::{InlayHint, InlayHintKind};
use crate::core::grapheme::grapheme_width;
use crate::core::position::line_len_no_eol;
use crate::core::width::{char_col_at_display, display_col};

/// One contiguous run on a line: real buffer text or a virtual inlay hint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinePiece {
    /// Real characters `char_start..char_end` (relative to `line_start`),
    /// spanning visual display columns `col_start..col_end`.
    Text {
        /// First char offset on the line.
        char_start: usize,
        /// Exclusive end char offset on the line.
        char_end: usize,
        /// First visual display column.
        col_start: usize,
        /// Exclusive end visual display column.
        col_end: usize,
    },
    /// A virtual inlay hint shown before `char_col`, spanning visual
    /// display columns `col_start..col_end`.
    Hint {
        /// Char offset on the line where the hint attaches.
        char_col: usize,
        /// Rendered text including optional padding spaces.
        text: String,
        /// Hint kind, if known.
        kind: Option<InlayHintKind>,
        /// First visual display column.
        col_start: usize,
        /// Exclusive end visual display column.
        col_end: usize,
    },
}

impl LinePiece {
    /// The exclusive end display column of this piece.
    pub fn col_end(&self) -> usize {
        match self {
            Self::Text { col_end, .. } | Self::Hint { col_end, .. } => *col_end,
        }
    }
}

/// The slice of `hints` (sorted by `pos`) that belong to `line`.
pub fn hints_on_line<'a>(text: &Rope, line: usize, hints: &'a [InlayHint]) -> &'a [InlayHint] {
    if hints.is_empty() || line >= text.len_lines() {
        return &[];
    }
    let start = text.line_to_char(line);
    let end = start + line_len_no_eol(text, line);
    let from = hints.partition_point(|h| h.pos < start);
    let to = hints.partition_point(|h| h.pos <= end);
    &hints[from..to]
}

/// Build the interleaved real-text and inlay-hint pieces of `line`.
pub fn line_layout(
    text: &Rope,
    line: usize,
    line_hints: &[InlayHint],
    tab_width: usize,
) -> Vec<LinePiece> {
    let line_start = text.line_to_char(line);
    let len = line_len_no_eol(text, line);
    let content = text.slice(line_start..line_start + len).to_string();
    let mut b = LayoutBuilder::new(line_hints, line_start, tab_width);
    for g in content.graphemes(true) {
        if b.has_hint_at(b.char_idx) {
            b.flush_text();
            b.push_hints_up_to(b.char_idx);
            (b.run_char, b.run_col) = (b.char_idx, b.col);
        }
        b.col += grapheme_width(g, tab_width, b.col);
        b.char_idx += g.chars().count();
    }
    b.flush_text();
    b.push_hints_up_to(len);
    b.out
}

struct LayoutBuilder<'a> {
    hints: &'a [InlayHint],
    line_start: usize,
    tab_width: usize,
    out: Vec<LinePiece>,
    col: usize,
    char_idx: usize,
    hint_idx: usize,
    run_char: usize,
    run_col: usize,
}

impl<'a> LayoutBuilder<'a> {
    fn new(hints: &'a [InlayHint], line_start: usize, tab_width: usize) -> Self {
        Self {
            hints,
            line_start,
            tab_width,
            out: Vec::new(),
            col: 0,
            char_idx: 0,
            hint_idx: 0,
            run_char: 0,
            run_col: 0,
        }
    }

    fn has_hint_at(&self, char_idx: usize) -> bool {
        self.hints
            .get(self.hint_idx)
            .is_some_and(|h| h.pos.saturating_sub(self.line_start) <= char_idx)
    }

    fn flush_text(&mut self) {
        if self.char_idx > self.run_char {
            self.out.push(LinePiece::Text {
                char_start: self.run_char,
                char_end: self.char_idx,
                col_start: self.run_col,
                col_end: self.col,
            });
        }
    }

    fn push_hints_up_to(&mut self, limit: usize) {
        while let Some(h) = self.hints.get(self.hint_idx) {
            let h_col = h.pos.saturating_sub(self.line_start);
            if h_col > limit {
                break;
            }
            let display = h.display_text();
            let w = slice_width(&display, self.tab_width, self.col);
            self.out.push(LinePiece::Hint {
                char_col: h_col,
                text: display,
                kind: h.kind,
                col_start: self.col,
                col_end: self.col + w,
            });
            self.col += w;
            self.hint_idx += 1;
        }
    }
}

/// Total visual display width of `line`, including `line_hints`.
pub fn visual_line_width(
    text: &Rope,
    line: usize,
    line_hints: &[InlayHint],
    tab_width: usize,
) -> usize {
    if line_hints.is_empty() {
        return display_col(text, line, line_len_no_eol(text, line), tab_width);
    }
    line_layout(text, line, line_hints, tab_width)
        .last()
        .map_or(0, LinePiece::col_end)
}

/// Visual display column of buffer char `char_col` on `line`.
///
/// A cursor on a real char sits after any hints attached to `char_col`.
/// A cursor at end of line sits after the last real char and before any
/// trailing hints at end of line.
pub fn visual_col_at(
    text: &Rope,
    line: usize,
    char_col: usize,
    line_hints: &[InlayHint],
    tab_width: usize,
) -> usize {
    if line_hints.is_empty() {
        return display_col(text, line, char_col, tab_width);
    }
    let line_start = text.line_to_char(line);
    let mut last_text_end = 0;
    for piece in line_layout(text, line, line_hints, tab_width) {
        if let LinePiece::Text {
            char_start,
            char_end,
            col_start,
            col_end,
        } = piece
        {
            if char_col >= char_start && char_col < char_end {
                return col_in_run(text, line_start, char_start, char_col, col_start, tab_width);
            }
            last_text_end = col_end;
        }
    }
    last_text_end
}

/// Visual display column spans covering real buffer chars `char_start..char_end`
/// on `line`, skipping virtual hint cells so highlights stay on real text.
pub fn visual_spans(
    text: &Rope,
    line: usize,
    char_start: usize,
    char_end: usize,
    line_hints: &[InlayHint],
    tab_width: usize,
) -> Vec<(usize, usize)> {
    if char_start >= char_end {
        return Vec::new();
    }
    if line_hints.is_empty() {
        let from = display_col(text, line, char_start, tab_width);
        let to = display_col(text, line, char_end, tab_width);
        return (to > from).then_some((from, to)).into_iter().collect();
    }
    let line_start = text.line_to_char(line);
    let mut out = Vec::new();
    for piece in line_layout(text, line, line_hints, tab_width) {
        let LinePiece::Text {
            char_start: ts,
            char_end: te,
            col_start,
            ..
        } = piece
        else {
            continue;
        };
        let (s, e) = (char_start.max(ts), char_end.min(te));
        if s < e {
            let from = col_in_run(text, line_start, ts, s, col_start, tab_width);
            let to = col_in_run(text, line_start, ts, e, col_start, tab_width);
            if to > from {
                out.push((from, to));
            }
        }
    }
    out
}

/// Buffer char column under visual column `target_col` on `line`.
///
/// Clicking inside a virtual hint maps to the char offset where the hint
/// attaches.
pub fn char_col_at_visual(
    text: &Rope,
    line: usize,
    target_col: usize,
    line_hints: &[InlayHint],
    tab_width: usize,
) -> usize {
    if line_hints.is_empty() {
        return char_col_at_display(text, line, target_col, tab_width);
    }
    let line_start = text.line_to_char(line);
    for piece in line_layout(text, line, line_hints, tab_width) {
        match piece {
            LinePiece::Hint {
                char_col, col_end, ..
            } if target_col < col_end => {
                return char_col;
            }
            LinePiece::Text {
                char_start,
                char_end,
                col_start,
                col_end,
            } if target_col < col_end => {
                return char_in_run(
                    text, line_start, char_start, char_end, col_start, target_col, tab_width,
                );
            }
            _ => {}
        }
    }
    line_len_no_eol(text, line)
}

fn slice_width(s: &str, tab_width: usize, start_col: usize) -> usize {
    let mut col = start_col;
    for g in s.graphemes(true) {
        col += grapheme_width(g, tab_width, col);
    }
    col - start_col
}

fn col_in_run(
    text: &Rope,
    line_start: usize,
    run_start: usize,
    target_char: usize,
    col_start: usize,
    tab_width: usize,
) -> usize {
    if target_char <= run_start {
        return col_start;
    }
    let slice = text
        .slice(line_start + run_start..line_start + target_char)
        .to_string();
    col_start + slice_width(&slice, tab_width, col_start)
}

fn char_in_run(
    text: &Rope,
    line_start: usize,
    run_start: usize,
    run_end: usize,
    col_start: usize,
    target_col: usize,
    tab_width: usize,
) -> usize {
    let slice = text
        .slice(line_start + run_start..line_start + run_end)
        .to_string();
    let mut col = col_start;
    let mut chars = run_start;
    for g in slice.graphemes(true) {
        col += grapheme_width(g, tab_width, col);
        if col > target_col {
            return chars;
        }
        chars += g.chars().count();
    }
    chars
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hint(pos: usize, label: &str) -> InlayHint {
        InlayHint {
            pos,
            label: label.to_string(),
            kind: Some(InlayHintKind::Type),
            padding_left: false,
            padding_right: false,
        }
    }

    #[test]
    fn cursor_and_spans_around_mid_line_hint() {
        let text = Rope::from_str("let x = 1;\n");
        let hints = [hint(5, ": i32")];
        let lh = hints_on_line(&text, 0, &hints);
        assert_eq!(visual_line_width(&text, 0, lh, 4), 15);
        assert_eq!(visual_col_at(&text, 0, 4, lh, 4), 4, "on 'x'");
        assert_eq!(visual_col_at(&text, 0, 5, lh, 4), 10, "on ' ' after hint");
        assert_eq!(visual_col_at(&text, 0, 6, lh, 4), 11, "on '='");
        assert_eq!(visual_col_at(&text, 0, 10, lh, 4), 15, "at EOL");
        // Syntax span for `x` (4..5) must not bleed into `: i32`.
        assert_eq!(visual_spans(&text, 0, 4, 5, lh, 4), vec![(4, 5)]);
        // Selection across `x =` (4..7) splits cleanly around the hint.
        assert_eq!(visual_spans(&text, 0, 4, 7, lh, 4), vec![(4, 5), (10, 12)]);
    }

    #[test]
    fn parameter_hint_and_trailing_eol_hint() {
        let text = Rope::from_str("add(1, 2)\n");
        let hints = [
            InlayHint {
                pos: 4,
                label: "a:".into(),
                kind: Some(InlayHintKind::Parameter),
                padding_left: false,
                padding_right: true,
            },
            InlayHint {
                pos: 7,
                label: "b:".into(),
                kind: Some(InlayHintKind::Parameter),
                padding_left: false,
                padding_right: true,
            },
            InlayHint {
                pos: 9,
                label: "-> i32".into(),
                kind: Some(InlayHintKind::Type),
                padding_left: true,
                padding_right: false,
            },
        ];
        let lh = hints_on_line(&text, 0, &hints);
        // Rendered: "add(a: 1, b: 2) -> i32" (len 22)
        assert_eq!(visual_line_width(&text, 0, lh, 4), 22);
        assert_eq!(visual_col_at(&text, 0, 3, lh, 4), 3, "on '('");
        assert_eq!(visual_col_at(&text, 0, 4, lh, 4), 7, "on '1' after 'a: '");
        assert_eq!(visual_col_at(&text, 0, 7, lh, 4), 13, "on '2' after 'b: '");
        assert_eq!(visual_col_at(&text, 0, 8, lh, 4), 14, "on ')'");
        assert_eq!(
            visual_col_at(&text, 0, 9, lh, 4),
            15,
            "EOL cursor sits before trailing hint"
        );
    }

    #[test]
    fn mouse_click_maps_back_through_hints() {
        let text = Rope::from_str("let x = 1;\n");
        let hints = [hint(5, ": i32")];
        let lh = hints_on_line(&text, 0, &hints);
        assert_eq!(char_col_at_visual(&text, 0, 4, lh, 4), 4);
        assert_eq!(char_col_at_visual(&text, 0, 6, lh, 4), 5, "inside hint");
        assert_eq!(char_col_at_visual(&text, 0, 10, lh, 4), 5, "on space");
        assert_eq!(char_col_at_visual(&text, 0, 11, lh, 4), 6, "on '='");
        assert_eq!(char_col_at_visual(&text, 0, 99, lh, 4), 10, "past EOL");
    }

    #[test]
    fn hints_with_tabs_and_wide_chars() {
        let text = Rope::from_str("a\t日\n");
        let hints = [hint(1, ":")];
        let lh = hints_on_line(&text, 0, &hints);
        // 'a' (0..1), ':' (1..2), '\t' expands to col 4 (2..4), '日' (4..6)
        assert_eq!(visual_line_width(&text, 0, lh, 4), 6);
        assert_eq!(visual_col_at(&text, 0, 1, lh, 4), 2, "on tab after hint");
        assert_eq!(visual_col_at(&text, 0, 2, lh, 4), 4, "on wide char");
    }
}
