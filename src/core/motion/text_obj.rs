//! Paragraph and sentence motions: `{ } ( )`.
//!
//! A paragraph boundary is an empty line. A sentence ends at `.`, `!` or
//! `?` followed by a blank or a line break; an empty line also ends a
//! sentence.

use ropey::Rope;

use crate::core::position::{last_line, line_end_char, line_len_no_eol, visible_line};

fn blank(text: &Rope, line: usize) -> bool {
    line_len_no_eol(text, line) == 0
}

/// `}`: the next empty line after the paragraph of the cursor. At the end
/// of the file, the end of the last line.
pub fn paragraph_forward(text: &Rope, pos: usize) -> Option<usize> {
    let last = last_line(text);
    let start_line = visible_line(text, pos);
    let mut line = start_line;
    while line < last && blank(text, line) {
        line += 1;
    }
    while line < last && !blank(text, line) {
        line += 1;
    }
    let target = if blank(text, line) && line != start_line {
        text.line_to_char(line)
    } else {
        line_end_char(text, last)
    };
    (target != pos).then_some(target)
}

/// `{`: the previous empty line before the paragraph of the cursor. At
/// the start of the file, position 0.
pub fn paragraph_back(text: &Rope, pos: usize) -> Option<usize> {
    let mut line = visible_line(text, pos);
    while line > 0 && blank(text, line) {
        line -= 1;
    }
    while line > 0 && !blank(text, line) {
        line -= 1;
    }
    let target = text.line_to_char(line);
    (target != pos).then_some(target)
}

fn is_end(c: char) -> bool {
    matches!(c, '.' | '!' | '?')
}

/// True for the chars between two sentences: a blank or a line break.
fn is_gap(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n')
}

/// `)`: the start of the next sentence.
pub fn sentence_forward(text: &Rope, pos: usize) -> Option<usize> {
    let len = text.len_chars();
    let mut i = pos;
    while i + 1 < len {
        let (c, next) = (text.char(i), text.char(i + 1));
        if (is_end(c) && is_gap(next)) || (c == '\n' && next == '\n') {
            let mut j = i + 1;
            while j < len
                && is_gap(text.char(j))
                && !(text.char(j) == '\n' && j + 1 < len && text.char(j + 1) == '\n')
            {
                j += 1;
            }
            if j > pos && j < len {
                return Some(j);
            }
        }
        i += 1;
    }
    None
}

/// `(`: the start of the current sentence, or of the previous one if the
/// cursor is already at a start.
pub fn sentence_back(text: &Rope, pos: usize) -> Option<usize> {
    let start = sentence_start(text, pos);
    if start < pos {
        return Some(start);
    }
    (start > 0).then(|| sentence_start(text, start - 1))
}

/// The start of the sentence that contains `pos`.
fn sentence_start(text: &Rope, pos: usize) -> usize {
    let mut j = pos;
    while j > 0 {
        let c = text.char(j - 1);
        let boundary = (is_gap(c) && j >= 2 && is_end(text.char(j - 2)))
            || (c == '\n' && j >= 2 && text.char(j - 2) == '\n');
        if boundary {
            break;
        }
        j -= 1;
    }
    let len = text.len_chars();
    while j < pos && j < len && is_gap(text.char(j)) {
        j += 1;
    }
    j
}
