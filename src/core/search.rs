//! Regex search: find a pattern across the rope, including across line breaks.
//!
//! `Pattern::new` compiles a search string with the vi additions from
//! ADR 0006: `\<` and `\>` are word boundaries, `\c` and `\C` force the
//! case, and without them a pattern with no upper-case letter ignores
//! case (smartcase). Multi-line anchor mode (`(?m)`) is enabled by
//! default so `^` and `$` still match line starts and ends while
//! constructs like `\n`, `\s+`, `(?s)` and `[^x]+` can span lines.
//!
//! `find` returns the first match after (or before) a position, and wraps
//! around the end of the text if `wrap` is true. Large buffers use
//! overlapping line-aligned windows to avoid copying the whole rope when
//! a match is nearby.

use std::borrow::Cow;
use std::ops::{Range, RangeInclusive};

use regex::Regex;
use ropey::Rope;

use crate::core::position::{clamp_normal, last_line, line_end_char};

/// Buffers up to this byte size are searched as one slice.
const SMALL_TEXT_BYTES: usize = 256 * 1024;
/// Byte size of one search window on large buffers.
const WINDOW_BYTES: usize = 256 * 1024;
/// Overlap between adjacent windows so cross-boundary matches are found.
const OVERLAP_BYTES: usize = 64 * 1024;
/// Context lines above and below the viewport for highlight scans on large buffers.
const CONTEXT_LINES: usize = 128;
/// Cap on buffer size for per-frame statusline match counts.
const MAX_COUNT_BYTES: usize = 2 * 1024 * 1024;

/// A compiled search pattern.
#[derive(Debug, Clone)]
pub struct Pattern {
    regex: Regex,
    source: String,
    text_anchors: bool,
}

impl Pattern {
    /// Compile `source`. See the module doc for the syntax.
    ///
    /// # Errors
    ///
    /// Returns `E383` with the source if the pattern is not valid.
    pub fn new(source: &str) -> Result<Pattern, String> {
        let (body, forced) = strip_case_flags(source);
        let ignore_case = forced.unwrap_or_else(|| !has_upper_case(&body));
        let translated = translate(&body);
        let flags = if ignore_case { "(?mi)" } else { "(?m)" };
        let full = format!("{flags}{translated}");
        let text_anchors = uses_text_anchors(&body);
        Regex::new(&full)
            .map(|regex| Pattern {
                regex,
                source: source.to_string(),
                text_anchors,
            })
            .map_err(|_| format!("E383: Invalid search string: {source}"))
    }

    /// The pattern as the user typed it.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The compiled regex, for captures in `:s`.
    pub fn regex(&self) -> &Regex {
        &self.regex
    }
}

/// True if `body` may depend on whole-text anchors (`\A`, `\z`, or `(?-m)`),
/// requiring full-text search instead of line-aligned windows.
fn uses_text_anchors(body: &str) -> bool {
    body.contains("\\A") || body.contains("\\z") || body.contains("-m")
}

/// Remove `\c` and `\C`. Return the rest and the forced case: `Some(true)`
/// to ignore case, `Some(false)` to match case.
fn strip_case_flags(source: &str) -> (String, Option<bool>) {
    let mut out = String::with_capacity(source.len());
    let mut forced = None;
    let mut chars = source.chars();
    while let Some(c) = chars.next() {
        match (c, c == '\\') {
            ('\\', true) => match chars.next() {
                Some('c') => forced = Some(true),
                Some('C') => forced = Some(false),
                Some(next) => {
                    out.push('\\');
                    out.push(next);
                }
                None => out.push('\\'),
            },
            (c, _) => out.push(c),
        }
    }
    (out, forced)
}

/// True if `s` has an upper-case letter outside an escape (`\S` does not
/// count).
fn has_upper_case(s: &str) -> bool {
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if c.is_uppercase() {
            return true;
        }
    }
    false
}

/// Translate the vi escapes `\<` and `\>` to `\b`.
fn translate(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('<' | '>') => out.push_str("\\b"),
            Some(next) => {
                out.push('\\');
                out.push(next);
            }
            None => out.push_str("\\\\"),
        }
    }
    out
}

/// One match, as char indices, and whether the search wrapped to find it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    /// The first char of the match.
    pub start: usize,
    /// The char after the match.
    pub end: usize,
    /// True if the search went past the end (or start) of the text.
    pub wrapped: bool,
}

/// End char index of the searchable text: excludes a single trailing `\n`
/// so anchors never match the phantom empty line after the final newline.
pub fn searchable_end(text: &Rope) -> usize {
    line_end_char(text, last_line(text))
}

/// Borrow `text[start..end]` when it fits in one rope chunk, else copy it.
pub fn slice_text(text: &Rope, start: usize, end: usize) -> Cow<'_, str> {
    let slice = text.slice(start..end);
    match slice.as_str() {
        Some(s) => Cow::Borrowed(s),
        None => Cow::Owned(slice.to_string()),
    }
}

/// Convert a byte match inside a slice starting at `base_byte` to char indices.
fn byte_span_to_chars(text: &Rope, base_byte: usize, m: regex::Match<'_>) -> (usize, usize) {
    (
        text.byte_to_char(base_byte + m.start()),
        text.byte_to_char(base_byte + m.end()),
    )
}

/// The matches of `pattern` in `line`, as absolute `(start, end)` char
/// indices, in order. The line ending is not part of the searched text.
pub fn matches_in_line(text: &Rope, line: usize, pattern: &Pattern) -> Vec<(usize, usize)> {
    if line >= text.len_lines() {
        return Vec::new();
    }
    let start = text.line_to_char(line);
    let end = line_end_char(text, line);
    let base_byte = text.char_to_byte(start);
    let content = slice_text(text, start, end);
    pattern
        .regex
        .find_iter(&content)
        .map(|m| byte_span_to_chars(text, base_byte, m))
        .collect()
}

/// All non-overlapping matches of `pattern` across `text`, in order.
pub fn matches_in_text(text: &Rope, pattern: &Pattern) -> Vec<(usize, usize)> {
    let end = searchable_end(text);
    let content = slice_text(text, 0, end);
    pattern
        .regex
        .find_iter(&content)
        .map(|m| byte_span_to_chars(text, 0, m))
        .collect()
}

/// Matches of `pattern` that intersect the 0-based `lines` range, as
/// absolute `(start, end)` char indices, in order.
pub fn matches_in_lines(
    text: &Rope,
    lines: Range<usize>,
    pattern: &Pattern,
) -> Vec<(usize, usize)> {
    let last = last_line(text);
    if lines.is_empty() || lines.start > last {
        return Vec::new();
    }
    let vis_first = lines.start;
    let vis_last = lines.end.saturating_sub(1).min(last);
    let vis_start = text.line_to_char(vis_first);
    let vis_end = line_end_char(text, vis_last);
    let (search_start, search_end) = if text.len_bytes() <= SMALL_TEXT_BYTES || pattern.text_anchors
    {
        (0, searchable_end(text))
    } else {
        let pad_first = vis_first.saturating_sub(CONTEXT_LINES);
        let pad_last = (vis_last + CONTEXT_LINES).min(last);
        (text.line_to_char(pad_first), line_end_char(text, pad_last))
    };
    let base_byte = text.char_to_byte(search_start);
    let content = slice_text(text, search_start, search_end);
    let mut out = Vec::new();
    for m in pattern.regex.find_iter(&content) {
        let (s, e) = byte_span_to_chars(text, base_byte, m);
        if s > vis_end {
            break;
        }
        if (e > s && e > vis_start) || (e == s && s >= vis_start) {
            out.push((s, e));
        }
    }
    out
}

/// Count matches of `pattern` in `text` and return `(current, total)` where
/// `current` is the 1-based index of the match at `pos` (0 if none).
/// Returns `None` when there are no matches or `text` exceeds `MAX_COUNT_BYTES`.
pub fn match_count(text: &Rope, pattern: &Pattern, pos: usize) -> Option<(usize, usize)> {
    if text.len_bytes() > MAX_COUNT_BYTES {
        return None;
    }
    let end = searchable_end(text);
    let content = slice_text(text, 0, end);
    let mut total = 0usize;
    let mut current = 0usize;
    let mut exact = false;
    for m in pattern.regex.find_iter(&content) {
        let (s, e) = byte_span_to_chars(text, 0, m);
        total += 1;
        if pos >= s && pos < e.max(s + 1) {
            current = total;
            exact = true;
        } else if !exact && clamp_normal(text, s) == pos {
            current = total;
        }
    }
    (total > 0).then_some((current, total))
}

/// Lines in `range` (0-based, inclusive) where a match of `pattern` starts
/// (when `matching` is true) or does not start (when false).
pub fn matching_lines(
    text: &Rope,
    range: RangeInclusive<usize>,
    pattern: &Pattern,
    matching: bool,
) -> Vec<usize> {
    let start_line = *range.start();
    let end_line = (*range.end()).min(last_line(text));
    if start_line > end_line {
        return Vec::new();
    }
    let range_start = text.line_to_char(start_line);
    let range_end = line_end_char(text, end_line);
    let base_byte = text.char_to_byte(range_start);
    let content = slice_text(text, range_start, range_end);
    let mut hits = vec![false; end_line - start_line + 1];
    let mut line = start_line;
    while line <= end_line {
        let at = text.char_to_byte(text.line_to_char(line)) - base_byte;
        let Some(m) = pattern.regex.find_at(&content, at) else {
            break;
        };
        let hit_line = text.char_to_line(text.byte_to_char(base_byte + m.start()));
        if hit_line > end_line {
            break;
        }
        hits[hit_line - start_line] = true;
        line = hit_line + 1;
    }
    (start_line..=end_line)
        .filter(|&l| hits[l - start_line] == matching)
        .collect()
}

/// The first match of `pattern` that starts after `from` (`forward`) or
/// before it. With `wrap`, continue from the other end of the text.
pub fn find(
    text: &Rope,
    pattern: &Pattern,
    from: usize,
    forward: bool,
    wrap: bool,
) -> Option<Match> {
    let end = searchable_end(text);
    let from = from.min(end);
    if text.len_bytes() <= SMALL_TEXT_BYTES || pattern.text_anchors {
        find_full(text, end, pattern, from, forward, wrap)
    } else {
        find_windowed(text, end, pattern, from, forward, wrap)
    }
}

fn find_full(
    text: &Rope,
    end: usize,
    pattern: &Pattern,
    from: usize,
    forward: bool,
    wrap: bool,
) -> Option<Match> {
    let haystack = slice_text(text, 0, end);
    if forward {
        find_full_forward(text, &haystack, end, pattern, from, wrap)
    } else {
        find_full_backward(text, &haystack, pattern, from, wrap)
    }
}

fn find_full_forward(
    text: &Rope,
    haystack: &str,
    end: usize,
    pattern: &Pattern,
    from: usize,
    wrap: bool,
) -> Option<Match> {
    let ahead = (from < end)
        .then(|| pattern.regex.find_at(haystack, text.char_to_byte(from + 1)))
        .flatten()
        .map(|m| hit(byte_span_to_chars(text, 0, m), false));
    let around = || {
        pattern
            .regex
            .find(haystack)
            .map(|m| byte_span_to_chars(text, 0, m))
            .filter(|&(s, _)| s <= from)
            .map(|span| hit(span, true))
    };
    ahead.or_else(|| wrap.then(around).flatten())
}

fn find_full_backward(
    text: &Rope,
    haystack: &str,
    pattern: &Pattern,
    from: usize,
    wrap: bool,
) -> Option<Match> {
    let from_byte = text.char_to_byte(from);
    let mut before = None;
    let mut after = None;
    for m in pattern.regex.find_iter(haystack) {
        if m.start() < from_byte {
            before = Some(m);
        } else if before.is_some() || !wrap {
            break;
        } else {
            after = Some(m);
        }
    }
    before
        .map(|m| hit(byte_span_to_chars(text, 0, m), false))
        .or_else(|| after.map(|m| hit(byte_span_to_chars(text, 0, m), true)))
}

fn find_windowed(
    text: &Rope,
    end: usize,
    pattern: &Pattern,
    from: usize,
    forward: bool,
    wrap: bool,
) -> Option<Match> {
    if forward {
        let ahead = (from < end)
            .then(|| find_forward_range(text, end, pattern, from + 1, end))
            .flatten()
            .map(|span| hit(span, false));
        let around = || find_forward_range(text, end, pattern, 0, from).map(|span| hit(span, true));
        ahead.or_else(|| wrap.then(around).flatten())
    } else {
        let behind = find_backward_range(text, end, pattern, 0, from).map(|span| hit(span, false));
        let around =
            || find_backward_range(text, end, pattern, from, end + 1).map(|span| hit(span, true));
        behind.or_else(|| wrap.then(around).flatten())
    }
}

/// First match starting in `start_char..=max_start`, scanned in line-aligned
/// windows with overlap.
fn find_forward_range(
    text: &Rope,
    end: usize,
    pattern: &Pattern,
    start_char: usize,
    max_start: usize,
) -> Option<(usize, usize)> {
    let last = last_line(text);
    let end_bytes = text.char_to_byte(end);
    let mut win_line = text.char_to_line(start_char);
    let mut search_from = start_char;
    while search_from <= max_start {
        let win_start = text.line_to_char(win_line);
        let base_byte = text.char_to_byte(win_start);
        let target_byte = (base_byte + WINDOW_BYTES).min(end_bytes);
        let win_end_line = text.byte_to_line(target_byte).min(last);
        let win_end = line_end_char(text, win_end_line);
        let haystack = slice_text(text, win_start, win_end);
        let at = text.char_to_byte(search_from) - base_byte;
        if let Some(m) = pattern.regex.find_at(&haystack, at) {
            let span = byte_span_to_chars(text, base_byte, m);
            return (span.0 <= max_start).then_some(span);
        }
        if win_end_line >= last {
            break;
        }
        let next_byte = text.char_to_byte(win_end).saturating_sub(OVERLAP_BYTES);
        win_line = text.byte_to_line(next_byte).max(win_line + 1);
        search_from = text.line_to_char(win_line);
    }
    None
}

/// Last match starting in `min_start..max_start_excl`, scanned backward in
/// line-aligned windows with trailing overlap.
fn find_backward_range(
    text: &Rope,
    end: usize,
    pattern: &Pattern,
    min_start: usize,
    max_start_excl: usize,
) -> Option<(usize, usize)> {
    if min_start >= max_start_excl {
        return None;
    }
    let last = last_line(text);
    let end_bytes = text.char_to_byte(end);
    let min_line = text.char_to_line(min_start);
    let mut hi_line = text.char_to_line(max_start_excl - 1);
    loop {
        let hi_end_byte = text.char_to_byte(line_end_char(text, hi_line));
        let win_end_line = text
            .byte_to_line((hi_end_byte + OVERLAP_BYTES).min(end_bytes))
            .min(last);
        let win_start_byte = text
            .char_to_byte(text.line_to_char(hi_line))
            .saturating_sub(WINDOW_BYTES);
        let win_start_line = text.byte_to_line(win_start_byte).max(min_line);
        let win = text.line_to_char(win_start_line)..line_end_char(text, win_end_line);
        let found = last_match_in_window(text, win, pattern, min_start..max_start_excl);
        if found.is_some() || win_start_line <= min_line {
            return found;
        }
        hi_line = win_start_line - 1;
    }
}

/// Last match inside `win` whose start char falls in `bounds`.
fn last_match_in_window(
    text: &Rope,
    win: Range<usize>,
    pattern: &Pattern,
    bounds: Range<usize>,
) -> Option<(usize, usize)> {
    let base_byte = text.char_to_byte(win.start);
    let haystack = slice_text(text, win.start, win.end);
    let mut found = None;
    for m in pattern.regex.find_iter(&haystack) {
        let span = byte_span_to_chars(text, base_byte, m);
        if span.0 >= bounds.end {
            break;
        }
        if span.0 >= bounds.start {
            found = Some(span);
        }
    }
    found
}

fn hit((start, end): (usize, usize), wrapped: bool) -> Match {
    Match {
        start,
        end,
        wrapped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Pattern {
        Pattern::new(s).expect("valid pattern")
    }

    #[test]
    fn matches_in_line_uses_char_indices() {
        let text = Rope::from_str("日x日x\nx");
        assert_eq!(matches_in_line(&text, 0, &p("x")), vec![(1, 2), (3, 4)]);
        assert_eq!(matches_in_line(&text, 1, &p("x")), vec![(5, 6)]);
    }

    #[test]
    fn find_forward_backward_and_wrap() {
        let text = Rope::from_str("ab ab\nab");
        assert_eq!(
            find(&text, &p("ab"), 0, true, false),
            Some(Match {
                start: 3,
                end: 5,
                wrapped: false
            })
        );
        assert_eq!(find(&text, &p("ab"), 6, true, false), None);
        assert_eq!(
            find(&text, &p("ab"), 6, true, true).map(|m| (m.start, m.wrapped)),
            Some((0, true))
        );
        assert_eq!(
            find(&text, &p("ab"), 3, false, false).map(|m| m.start),
            Some(0)
        );
        assert_eq!(
            find(&text, &p("ab"), 0, false, true).map(|m| (m.start, m.wrapped)),
            Some((6, true))
        );
        assert_eq!(find(&text, &p("zz"), 0, true, true), None);
        assert_eq!(find(&Rope::new(), &p("a"), 0, true, true), None);
    }

    #[test]
    fn vi_additions() {
        let text = Rope::from_str("foobar foo Foo");
        assert_eq!(
            matches_in_line(&text, 0, &p("\\<foo\\>")),
            vec![(7, 10), (11, 14)]
        );
        assert_eq!(matches_in_line(&text, 0, &p("\\<foo\\>\\C")), vec![(7, 10)]);
        assert_eq!(matches_in_line(&text, 0, &p("Foo")), vec![(11, 14)]);
        assert_eq!(matches_in_line(&text, 0, &p("\\cFOO")).len(), 3);
        assert_eq!(matches_in_line(&text, 0, &p("o$")), vec![(13, 14)]);
        assert!(Pattern::new("a(").is_err());
    }

    #[test]
    fn multiline_patterns_and_unicode_char_indices() {
        let text = Rope::from_str("前日foo\nbar後\nfoo  \n  bar\n");
        assert_eq!(matches_in_text(&text, &p("日foo\\nbar")), vec![(1, 9)]);
        assert_eq!(
            matches_in_text(&text, &p("foo\\s+bar")),
            vec![(2, 9), (11, 22)]
        );
        assert_eq!(matches_in_text(&text, &p("(?s)前.*後")), vec![(0, 10)]);
        let neg = Rope::from_str("xa\nb\ncx\n");
        assert_eq!(matches_in_text(&neg, &p("[^x]+")), vec![(1, 6)]);
    }

    #[test]
    fn line_anchors_ignore_trailing_newline() {
        let text = Rope::from_str("a\nb\n");
        assert_eq!(matches_in_text(&text, &p("^")), vec![(0, 0), (2, 2)]);
        assert_eq!(matches_in_text(&text, &p("$")), vec![(1, 1), (3, 3)]);
        assert_eq!(matches_in_text(&text, &p("^$")), vec![]);

        let empty_last = Rope::from_str("a\n\n");
        assert_eq!(matches_in_text(&empty_last, &p("^$")), vec![(2, 2)]);
    }

    #[test]
    fn matches_in_lines_clips_to_visible_range() {
        let text = Rope::from_str("foo\nbar\nx\nfoo\nbar\n");
        assert_eq!(matches_in_lines(&text, 0..1, &p("foo\\nbar")), vec![(0, 7)]);
        assert_eq!(matches_in_lines(&text, 1..2, &p("foo\\nbar")), vec![(0, 7)]);
        assert_eq!(matches_in_lines(&text, 2..3, &p("foo\\nbar")), vec![]);
        assert_eq!(
            matches_in_lines(&text, 3..5, &p("foo\\nbar")),
            vec![(10, 17)]
        );
    }

    #[test]
    fn match_count_multiline_and_empty_regex() {
        let text = Rope::from_str("foo\nbar\nx\nfoo\nbar\n");
        assert_eq!(match_count(&text, &p("foo\\nbar"), 0), Some((1, 2)));
        assert_eq!(match_count(&text, &p("foo\\nbar"), 4), Some((1, 2)));
        assert_eq!(match_count(&text, &p("foo\\nbar"), 8), Some((0, 2)));
        assert_eq!(match_count(&text, &p("foo\\nbar"), 10), Some((2, 2)));
        assert_eq!(match_count(&text, &p("nope"), 0), None);
        assert!(match_count(&Rope::from_str("ab"), &p(""), 0).is_some());
    }

    #[test]
    fn windowed_search_on_large_buffer() {
        let mut s = String::with_capacity(SMALL_TEXT_BYTES + 20_000);
        s.push_str("alpha\nbeta\n");
        while s.len() < SMALL_TEXT_BYTES - 10 {
            s.push_str("0123456789abcdef\n");
        }
        let mid_char = s.chars().count();
        s.push_str("alpha\nbeta\n");
        for _ in 0..200 {
            s.push_str("zzzzzzzzzzzzzzzz\n");
        }
        let end_char = s.chars().count();
        s.push_str("alpha\nbeta\n");
        let text = Rope::from_str(&s);
        assert!(text.len_bytes() > SMALL_TEXT_BYTES);

        let pat = p("alpha\\nbeta");
        assert_eq!(
            find(&text, &pat, 0, true, false),
            Some(Match {
                start: mid_char,
                end: mid_char + 10,
                wrapped: false,
            })
        );
        assert_eq!(
            find(&text, &pat, mid_char, true, false),
            Some(Match {
                start: end_char,
                end: end_char + 10,
                wrapped: false,
            })
        );
        assert_eq!(
            find(&text, &pat, end_char, true, true),
            Some(Match {
                start: 0,
                end: 10,
                wrapped: true,
            })
        );
        assert_eq!(
            find(&text, &pat, end_char, false, false),
            Some(Match {
                start: mid_char,
                end: mid_char + 10,
                wrapped: false,
            })
        );
        assert_eq!(
            find(&text, &pat, 0, false, true),
            Some(Match {
                start: end_char,
                end: end_char + 10,
                wrapped: true,
            })
        );
    }
}
