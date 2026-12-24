//! Convert between char indices and LSP positions.
//!
//! An LSP position is `(line, character)`. The unit of `character` is the
//! position encoding that the server chose in `initialize`:
//!
//! | Encoding | `character` counts | Conversion |
//! |---|---|---|
//! | `utf-32` | chars | none: it is the char offset in the line |
//! | `utf-16` | UTF-16 code units | a char above U+FFFF counts 2 |
//!
//! vibi offers `utf-32` first. Servers that do not support it use `utf-16`,
//! the LSP default. A position past the end of a line or the text is
//! clamped, as the LSP spec asks.

use ropey::Rope;

use super::json::Json;
use crate::core::position::line_len_no_eol;
use crate::obj;

/// The unit of the `character` field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Encoding {
    /// Chars (Unicode scalar values).
    Utf32,
    /// UTF-16 code units. The LSP default.
    #[default]
    Utf16,
}

impl Encoding {
    /// The encoding for the name in `capabilities.positionEncoding`.
    pub fn from_name(name: Option<&str>) -> Self {
        if name == Some("utf-32") {
            Encoding::Utf32
        } else {
            Encoding::Utf16
        }
    }
}

/// The LSP `(line, character)` of char index `pos`.
pub fn to_lsp(text: &Rope, pos: usize, enc: Encoding) -> (usize, usize) {
    let pos = pos.min(text.len_chars());
    let line = text.char_to_line(pos);
    let start = text.line_to_char(line);
    let character = match enc {
        Encoding::Utf32 => pos - start,
        Encoding::Utf16 => text.slice(start..pos).chars().map(char::len_utf16).sum(),
    };
    (line, character)
}

/// The char index of the LSP `(line, character)`, clamped to the line.
pub fn from_lsp(text: &Rope, line: usize, character: usize, enc: Encoding) -> usize {
    if line >= text.len_lines() {
        return text.len_chars();
    }
    let start = text.line_to_char(line);
    let len = line_len_no_eol(text, line);
    let offset = match enc {
        Encoding::Utf32 => character.min(len),
        Encoding::Utf16 => utf16_to_chars(text.line(line).chars().take(len), character),
    };
    start + offset
}

/// The number of chars that cover `units` UTF-16 code units. A unit in
/// the middle of a surrogate pair rounds down.
fn utf16_to_chars(chars: impl Iterator<Item = char>, units: usize) -> usize {
    let mut used = 0;
    let mut count = 0;
    for c in chars {
        used += c.len_utf16();
        if used > units {
            break;
        }
        count += 1;
    }
    count
}

/// An LSP `Position` object.
pub fn position_json(text: &Rope, pos: usize, enc: Encoding) -> Json {
    let (line, character) = to_lsp(text, pos, enc);
    obj! { "line" => line, "character" => character }
}

/// An LSP `Range` object.
pub fn range_json(text: &Rope, start: usize, end: usize, enc: Encoding) -> Json {
    obj! { "start" => position_json(text, start, enc), "end" => position_json(text, end, enc) }
}

/// The char index of an LSP `Position` object.
pub fn position_from_json(text: &Rope, pos: &Json, enc: Encoding) -> Option<usize> {
    let line = pos.get("line")?.as_usize()?;
    let character = pos.get("character")?.as_usize()?;
    Some(from_lsp(text, line, character, enc))
}

/// The char range of an LSP `Range` object.
pub fn range_from_json(text: &Rope, range: &Json, enc: Encoding) -> Option<(usize, usize)> {
    let start = position_from_json(text, range.get("start")?, enc)?;
    let end = position_from_json(text, range.get("end")?, enc)?;
    Some((start, end.max(start)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_utf16_surrogates() {
        let text = Rope::from_str("a😀b\nxé\n");
        assert_eq!(to_lsp(&text, 2, Encoding::Utf16), (0, 3));
        assert_eq!(to_lsp(&text, 2, Encoding::Utf32), (0, 2));
        assert_eq!(from_lsp(&text, 0, 3, Encoding::Utf16), 2);
        assert_eq!(
            from_lsp(&text, 0, 2, Encoding::Utf16),
            1,
            "inside the pair rounds down"
        );
        assert_eq!(from_lsp(&text, 1, 2, Encoding::Utf32), 6);
        assert_eq!(
            from_lsp(&text, 1, 99, Encoding::Utf16),
            6,
            "clamped to the line"
        );
        assert_eq!(from_lsp(&text, 9, 0, Encoding::Utf16), 7, "past the text");
        assert_eq!(to_lsp(&text, 7, Encoding::Utf16), (2, 0));
    }
}
