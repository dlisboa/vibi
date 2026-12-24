//! Line layout with inline LSP inlay hints.
//!
//! A line with inlay hints mixes real buffer text and virtual hint text.
//! All visual column math (rendering, cursor alignment, horizontal
//! scrolling, soft-wrap and mouse clicks) uses `VisualLine` so that
//! screen cells and buffer positions stay in sync.

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

use super::lsp_state::{InlayHint, InlayHintKind};
use crate::core::grapheme::grapheme_width;
use crate::core::position::{line_bounds, line_len_no_eol, line_text};
use crate::core::reflow::str_display_width;
use crate::core::width::{char_col_at_display, chars_before_col, display_col};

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

/// One line of a document as the screen shows it: the buffer text with the
/// inlay hints between the chars.
///
/// The methods convert between a char column (an offset in the line) and a
/// visual column (screen cells from the start of the line, hints included).
/// `Editor::visual_line` makes one with the hints that are shown now.
#[derive(Debug, Clone, Copy)]
pub struct VisualLine<'a> {
    text: &'a Rope,
    line: usize,
    /// The hints on this line only.
    hints: &'a [InlayHint],
    tab_width: usize,
}

impl<'a> VisualLine<'a> {
    /// Line `line` of `text`. `hints` are the hints of the whole document,
    /// sorted by `pos`.
    pub fn new(text: &'a Rope, line: usize, hints: &'a [InlayHint], tab_width: usize) -> Self {
        Self {
            text,
            line,
            hints: hints_on_line(text, line, hints),
            tab_width,
        }
    }

    /// True if at least one hint is on the line.
    pub fn has_hints(&self) -> bool {
        !self.hints.is_empty()
    }

    /// The runs of real text and the hints of the line, from left to right.
    pub fn pieces(&self) -> Vec<LinePiece> {
        let line_start = self.text.line_to_char(self.line);
        let mut b = LayoutBuilder::new(self.hints, line_start, self.tab_width);
        for g in line_text(self.text, self.line).graphemes(true) {
            if b.has_hint_at(b.char_idx) {
                b.flush_text();
                b.push_hints_up_to(b.char_idx);
                (b.run_char, b.run_col) = (b.char_idx, b.col);
            }
            b.col += grapheme_width(g, self.tab_width, b.col);
            b.char_idx += g.chars().count();
        }
        b.flush_text();
        b.push_hints_up_to(line_len_no_eol(self.text, self.line));
        b.out
    }

    /// The width of the line in cells.
    pub fn width(&self) -> usize {
        if !self.has_hints() {
            return self.display_col(line_len_no_eol(self.text, self.line));
        }
        self.pieces().last().map_or(0, LinePiece::col_end)
    }

    /// The number of screen rows of the line with soft wrap, in a window of
    /// `body_w` cells. An empty line has one row.
    pub fn rows(&self, body_w: usize) -> usize {
        self.width().max(1).div_ceil(body_w)
    }

    /// The visual column of the char at `char_col`.
    ///
    /// A cursor on a real char sits after any hints attached to `char_col`.
    /// A cursor at end of line sits after the last real char and before any
    /// trailing hints at end of line.
    pub fn col_of(&self, char_col: usize) -> usize {
        if !self.has_hints() {
            return self.display_col(char_col);
        }
        let mut last_text_end = 0;
        for piece in self.pieces() {
            if let LinePiece::Text {
                char_start,
                char_end,
                col_start,
                col_end,
            } = piece
            {
                if char_col >= char_start && char_col < char_end {
                    return self.col_in_run(char_start, col_start, char_col);
                }
                last_text_end = col_end;
            }
        }
        last_text_end
    }

    /// The visual columns that the real chars `char_start..char_end` cover.
    /// A hint between them splits the span, so that a highlight stays on
    /// real text.
    pub fn spans(&self, char_start: usize, char_end: usize) -> Vec<(usize, usize)> {
        if char_start >= char_end {
            return Vec::new();
        }
        if !self.has_hints() {
            let (from, to) = (self.display_col(char_start), self.display_col(char_end));
            return (to > from).then_some((from, to)).into_iter().collect();
        }
        let mut out = Vec::new();
        for piece in self.pieces() {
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
                let from = self.col_in_run(ts, col_start, s);
                let to = self.col_in_run(ts, col_start, e);
                if to > from {
                    out.push((from, to));
                }
            }
        }
        out
    }

    /// The char column under the visual column `target_col`.
    ///
    /// A column in a hint gives the char column where the hint attaches.
    /// A column past the end of the line gives the line length.
    pub fn char_at(&self, target_col: usize) -> usize {
        if !self.has_hints() {
            return char_col_at_display(self.text, self.line, target_col, self.tab_width);
        }
        for piece in self.pieces() {
            match piece {
                LinePiece::Hint {
                    char_col, col_end, ..
                } if target_col < col_end => return char_col,
                LinePiece::Text {
                    char_start,
                    char_end,
                    col_start,
                    col_end,
                } if target_col < col_end => {
                    let run = self.chars(char_start, char_end);
                    return char_start
                        + chars_before_col(&run, col_start, target_col, self.tab_width);
                }
                _ => {}
            }
        }
        line_len_no_eol(self.text, self.line)
    }

    /// The column of `char_col` without hints.
    fn display_col(&self, char_col: usize) -> usize {
        display_col(self.text, self.line, char_col, self.tab_width)
    }

    /// The chars `start..end` of the line.
    fn chars(&self, start: usize, end: usize) -> String {
        let line_start = self.text.line_to_char(self.line);
        self.text
            .slice(line_start + start..line_start + end)
            .to_string()
    }

    /// The visual column of `char_col`, in the run of text that starts at
    /// `run_start` and at the visual column `run_col`.
    fn col_in_run(&self, run_start: usize, run_col: usize, char_col: usize) -> usize {
        let before = self.chars(run_start, char_col);
        run_col + str_display_width(&before, self.tab_width, run_col)
    }
}

/// The slice of `hints` (sorted by `pos`) that belong to `line`.
fn hints_on_line<'a>(text: &Rope, line: usize, hints: &'a [InlayHint]) -> &'a [InlayHint] {
    if hints.is_empty() || line >= text.len_lines() {
        return &[];
    }
    let bounds = line_bounds(text, line);
    let from = hints.partition_point(|h| h.pos < bounds.start);
    let to = hints.partition_point(|h| h.pos <= bounds.end);
    &hints[from..to]
}

/// Collects the pieces of one line, from left to right.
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
            let w = str_display_width(&display, self.tab_width, self.col);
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
        let line = VisualLine::new(&text, 0, &hints, 4);
        assert_eq!(line.width(), 15);
        assert_eq!(line.col_of(4), 4, "on 'x'");
        assert_eq!(line.col_of(5), 10, "on ' ' after hint");
        assert_eq!(line.col_of(6), 11, "on '='");
        assert_eq!(line.col_of(10), 15, "at EOL");
        // Syntax span for `x` (4..5) must not bleed into `: i32`.
        assert_eq!(line.spans(4, 5), vec![(4, 5)]);
        // Selection across `x =` (4..7) splits cleanly around the hint.
        assert_eq!(line.spans(4, 7), vec![(4, 5), (10, 12)]);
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
        let line = VisualLine::new(&text, 0, &hints, 4);
        // Rendered: "add(a: 1, b: 2) -> i32" (len 22)
        assert_eq!(line.width(), 22);
        assert_eq!(line.col_of(3), 3, "on '('");
        assert_eq!(line.col_of(4), 7, "on '1' after 'a: '");
        assert_eq!(line.col_of(7), 13, "on '2' after 'b: '");
        assert_eq!(line.col_of(8), 14, "on ')'");
        assert_eq!(line.col_of(9), 15, "EOL cursor sits before trailing hint");
    }

    #[test]
    fn mouse_click_maps_back_through_hints() {
        let text = Rope::from_str("let x = 1;\n");
        let hints = [hint(5, ": i32")];
        let line = VisualLine::new(&text, 0, &hints, 4);
        assert_eq!(line.char_at(4), 4);
        assert_eq!(line.char_at(6), 5, "inside hint");
        assert_eq!(line.char_at(10), 5, "on space");
        assert_eq!(line.char_at(11), 6, "on '='");
        assert_eq!(line.char_at(99), 10, "past EOL");
    }

    #[test]
    fn hints_with_tabs_and_wide_chars() {
        let text = Rope::from_str("a\t日\n");
        let hints = [hint(1, ":")];
        let line = VisualLine::new(&text, 0, &hints, 4);
        // 'a' (0..1), ':' (1..2), '\t' expands to col 4 (2..4), '日' (4..6)
        assert_eq!(line.width(), 6);
        assert_eq!(line.col_of(1), 2, "on tab after hint");
        assert_eq!(line.col_of(2), 4, "on wide char");
    }
}
