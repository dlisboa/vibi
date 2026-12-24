//! Ex ranges: which lines an ex command acts on.
//!
//! ```text
//! range   := "%" | address [ ("," | ";") address ]
//! address := [ base ] offset*
//! base    := N | "." | "$" | "'" mark | "/" pattern "/" | "?" pattern "?"
//! offset  := ("+" | "-") [ N ]
//! ```
//!
//! An address without a base and with an offset uses the cursor line:
//! `:+2` is two lines down. With `;`, the first address becomes the current
//! line for the second: `:2;+1` is lines 2 to 3. A backward range is
//! swapped. Lines past the end are clamped to the last line.
//!
//! `split` finds where the range text ends (a pattern can hold any char),
//! and `evaluate` turns the text into lines.

use ropey::Rope;

use crate::core::position::last_line;
use crate::core::search::{Pattern, find};
use crate::editor::marks::Marks;

/// Lines `start..=end`, counted from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineRange {
    /// The first line.
    pub start: usize,
    /// The last line, included.
    pub end: usize,
}

impl LineRange {
    /// One line.
    pub fn single(line: usize) -> Self {
        Self {
            start: line,
            end: line,
        }
    }
}

/// What `evaluate` needs from the editor.
#[derive(Debug, Clone, Copy)]
pub struct RangeCtx<'a> {
    /// The text.
    pub text: &'a Rope,
    /// The cursor line.
    pub line: usize,
    /// The marks of the document.
    pub marks: &'a Marks,
    /// The last search, for `//` with an empty pattern.
    pub last_search: Option<&'a Pattern>,
}

/// Split `line` into the range text and the rest.
pub fn split(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'0'..=b'9' | b'.' | b'$' | b'%' | b',' | b';' | b'+' | b'-' | b' ' => i += 1,
            // The name of a mark can be a char of several bytes.
            b'\'' => i += 1 + line[i + 1..].chars().next().map_or(0, char::len_utf8),
            delim @ (b'/' | b'?') => i = skip_pattern(bytes, i + 1, delim),
            _ => break,
        }
    }
    (line[..i].trim_end(), &line[i..])
}

/// The index after the closing delimiter of a pattern that starts at
/// `from`. A backslash escapes the next char.
fn skip_pattern(bytes: &[u8], from: usize, delim: u8) -> usize {
    let mut i = from;
    while i < bytes.len() && bytes[i] != delim {
        i += if bytes[i] == b'\\' { 2 } else { 1 };
    }
    (i + 1).min(bytes.len())
}

/// Evaluate range text. `None` if the text is empty.
///
/// # Errors
///
/// Returns `E20` for a mark that is not set, `E486` for a pattern with no
/// match, or `E383` for an invalid pattern.
pub fn evaluate(range: &str, ctx: &RangeCtx<'_>) -> Result<Option<LineRange>, String> {
    let range = range.trim();
    if range.is_empty() {
        return Ok(None);
    }
    if range == "%" {
        return Ok(Some(LineRange {
            start: 0,
            end: last_line(ctx.text),
        }));
    }
    let mut rest = range;
    let first = address(&mut rest, ctx, ctx.line)?;
    let mut ctx2 = *ctx;
    let second = match rest.chars().next() {
        Some(sep @ (',' | ';')) => {
            rest = &rest[1..];
            if sep == ';' {
                ctx2.line = first;
            }
            address(&mut rest, &ctx2, ctx2.line)?
        }
        _ => first,
    };
    Ok(Some(LineRange {
        start: first.min(second),
        end: first.max(second),
    }))
}

/// Parse one address from the start of `rest` and advance `rest`.
///
/// # Errors
///
/// As `evaluate`.
pub fn address(rest: &mut &str, ctx: &RangeCtx<'_>, current: usize) -> Result<usize, String> {
    let last = last_line(ctx.text);
    *rest = rest.trim_start();
    let mut line = base(rest, ctx, current)?;
    while let Some(sign) = rest.chars().next().filter(|c| *c == '+' || *c == '-') {
        *rest = &rest[1..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        *rest = &rest[digits.len()..];
        let n: usize = digits.parse().unwrap_or(1);
        line = if sign == '+' {
            line.saturating_add(n)
        } else {
            line.saturating_sub(n)
        };
    }
    Ok(line.min(last))
}

/// The base of an address: a number, `.`, `$`, a mark or a pattern. With
/// none, the current line.
fn base(rest: &mut &str, ctx: &RangeCtx<'_>, current: usize) -> Result<usize, String> {
    let mut chars = rest.chars();
    let line = match chars.next() {
        Some(c) if c.is_ascii_digit() => {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            *rest = &rest[digits.len()..];
            return Ok(digits.parse::<usize>().unwrap_or(1).saturating_sub(1));
        }
        Some('.') => current,
        Some('$') => last_line(ctx.text),
        Some('\'') => {
            let name = chars.next().ok_or("E20: Mark not set")?;
            let pos = ctx.marks.get(name).ok_or("E20: Mark not set")?;
            *rest = &rest[1 + name.len_utf8()..];
            return Ok(ctx.text.char_to_line(pos.min(ctx.text.len_chars())));
        }
        Some(delim @ ('/' | '?')) => return pattern_line(rest, ctx, current, delim),
        _ => return Ok(current),
    };
    *rest = &rest[1..];
    Ok(line)
}

/// `/pat/` (the next line that matches, after the current line) or `?pat?`
/// (the previous one). The search wraps.
fn pattern_line(
    rest: &mut &str,
    ctx: &RangeCtx<'_>,
    current: usize,
    delim: char,
) -> Result<usize, String> {
    let end = skip_pattern(rest.as_bytes(), 1, delim as u8);
    let body = rest[1..end].strip_suffix(delim).unwrap_or(&rest[1..end]);
    *rest = &rest[end..];
    let owned;
    let pattern = if body.is_empty() {
        ctx.last_search
            .ok_or("E35: No previous regular expression")?
    } else {
        owned = Pattern::new(body)?;
        &owned
    };
    let text = ctx.text;
    let from = if delim == '/' {
        crate::core::position::line_end_char(text, current)
    } else {
        text.line_to_char(current)
    };
    let found = find(text, pattern, from, delim == '/', true)
        .ok_or_else(|| format!("E486: Pattern not found: {}", pattern.source()))?;
    Ok(text.char_to_line(found.start))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(range: &str, text: &str, line: usize) -> Result<Option<(usize, usize)>, String> {
        let text = Rope::from_str(text);
        let mut marks = Marks::default();
        marks.set('a', 2);
        let ctx = RangeCtx {
            text: &text,
            line,
            marks: &marks,
            last_search: None,
        };
        evaluate(range, &ctx).map(|r| r.map(|r| (r.start, r.end)))
    }

    #[test]
    fn numbers_dots_dollars_offsets() {
        let t = "a\nb\nc\nd\n";
        assert_eq!(eval("2,3", t, 0), Ok(Some((1, 2))));
        assert_eq!(eval(".,$", t, 1), Ok(Some((1, 3))));
        assert_eq!(eval("%", t, 1), Ok(Some((0, 3))));
        assert_eq!(eval("+1", t, 1), Ok(Some((2, 2))));
        assert_eq!(eval(".-1,.+1", t, 2), Ok(Some((1, 3))));
        assert_eq!(eval("2;+1", t, 0), Ok(Some((1, 2))));
        assert_eq!(eval("3,1", t, 0), Ok(Some((0, 2))));
        assert_eq!(eval("99", t, 0), Ok(Some((3, 3))));
        assert_eq!(eval("", t, 0), Ok(None));
    }

    #[test]
    fn marks_and_patterns() {
        let t = "a\nb\nfoo\nd\n";
        assert_eq!(eval("'a", t, 0), Ok(Some((1, 1))));
        assert_eq!(eval("'z", t, 0), Err("E20: Mark not set".to_string()));
        assert_eq!(eval("/foo/", t, 0), Ok(Some((2, 2))));
        assert_eq!(eval("?a?", t, 3), Ok(Some((0, 0))));
        assert!(eval("/zz/", t, 0).is_err_and(|e| e.starts_with("E486")));
    }

    #[test]
    fn split_range_and_command() {
        assert_eq!(split("2,3d"), ("2,3", "d"));
        assert_eq!(split("/a,b/,/c/s/x/y/"), ("/a,b/,/c/", "s/x/y/"));
        assert_eq!(split("'a,'bd"), ("'a,'b", "d"));
        assert_eq!(split("s/a/b/"), ("", "s/a/b/"));
        assert_eq!(split("%>"), ("%", ">"));
        assert_eq!(split("'é,'日d"), ("'é,'日", "d"));
        assert_eq!(split("'"), ("'", ""), "a mark without a name");
        assert_eq!(split("/\\é"), ("/\\é", ""), "a pattern without an end");
    }
}
