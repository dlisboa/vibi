//! Text objects: regions around the cursor, for `diw`, `ci(`, `vi"`.
//!
//! `select` returns the range of an object at a position, or `None` if
//! there is no such object. "Inner" objects (`i…`) exclude the
//! surrounding white space or delimiters; "around" objects (`a…`) include
//! them.
//!
//! | Object | Inner | Around |
//! |---|---|---|
//! | word, WORD | the run of same-class chars | plus trailing white space (or leading, at the end of a line) |
//! | sentence | up to and with `.` `!` `?` | plus trailing white space |
//! | paragraph (linewise) | the block of non-blank (or blank) lines | plus the blank lines after it |
//! | `( ) [ ] { } < >` | between the pair | with the pair |
//! | `" ' \`` | between the quotes, on one line | with the quotes and trailing white space |
//! | tag | between `<x>` and `</x>` | with the tags |
//!
//! A pair or a quote that does not contain the cursor is searched forward
//! on the line, as Vim 9 does: `ci(` on `|foo(bar)` changes `bar`.
//!
//! `word_at` is not an object of `select`. It gives the word that `*` and
//! `<C-n>` search for.

use std::ops::Range;

use ropey::Rope;

use crate::core::chars::{CharClass, char_class, is_word};
use crate::core::position::{
    indent_end, last_line, line_bounds, line_end_char, line_len_no_eol, next_line_start,
    visible_line,
};

/// A kind of text object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextObject {
    /// `w`, or `W` if `big`.
    Word {
        /// True for `W`.
        big: bool,
    },
    /// `s`
    Sentence,
    /// `p`
    Paragraph,
    /// A bracket pair: `(`, `[`, `{`, `<`.
    Pair {
        /// The open char.
        open: char,
        /// The close char.
        close: char,
    },
    /// A quote: `"`, `'` or a backtick.
    Quote(char),
    /// An XML/HTML tag pair.
    Tag,
    /// A node of the syntax tree (`af`, `ic`, `aa`). `select` does not know
    /// syntax trees and returns `None`; `commands::objects` handles it.
    Syntax(SyntaxObject),
}

/// The syntax text objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxObject {
    /// `af`, `if`: a function, or its body.
    Function,
    /// `ac`, `ic`: a class, struct, enum, impl or trait, or its body.
    Class,
    /// `aa`, `ia`: a parameter or argument, with or without its comma.
    Parameter,
    /// `a/`, `i/`: a comment.
    Comment,
}

impl SyntaxObject {
    /// The capture name in the queries: `function`, `class` …
    pub fn capture(self) -> &'static str {
        match self {
            SyntaxObject::Function => "function",
            SyntaxObject::Class => "class",
            SyntaxObject::Parameter => "parameter",
            SyntaxObject::Comment => "comment",
        }
    }
}

/// The range of a text object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectRange {
    /// The first char.
    pub start: usize,
    /// The char after the last char.
    pub end: usize,
    /// True for whole lines (paragraphs).
    pub linewise: bool,
}

impl TextObject {
    /// A one-line description, for which-key and the reference docs.
    pub fn doc(self) -> &'static str {
        match self {
            TextObject::Word { big: false } => "word",
            TextObject::Word { big: true } => "WORD",
            TextObject::Sentence => "sentence",
            TextObject::Paragraph => "paragraph",
            TextObject::Pair { open: '(', .. } => "( ) block",
            TextObject::Pair { open: '[', .. } => "[ ] block",
            TextObject::Pair { open: '{', .. } => "{ } block",
            TextObject::Pair { .. } => "< > block",
            TextObject::Quote('"') => "\" string",
            TextObject::Quote('\'') => "' string",
            TextObject::Quote(_) => "` string",
            TextObject::Tag => "tag block",
            TextObject::Syntax(SyntaxObject::Function) => "function (syntax)",
            TextObject::Syntax(SyntaxObject::Class) => "class or type (syntax)",
            TextObject::Syntax(SyntaxObject::Parameter) => "parameter or argument (syntax)",
            TextObject::Syntax(SyntaxObject::Comment) => "comment (syntax)",
        }
    }
}

/// The word (letters, digits, `_`) at `pos`, or the first word after `pos` on
/// the line.
pub fn word_at(text: &Rope, pos: usize) -> Option<Range<usize>> {
    let line = text.char_to_line(pos.min(text.len_chars()));
    let in_word = (pos..line_end_char(text, line)).find(|&i| is_word(text.char(i)))?;
    Some(word_start(text, in_word)..word_end(text, in_word))
}

/// The start of the word that holds `pos` or ends at `pos`. If there is no
/// such word, `pos`.
pub fn word_start(text: &Rope, pos: usize) -> usize {
    let pos = pos.min(text.len_chars());
    let before = text.chars_at(pos).reversed();
    pos - before.take_while(|&c| is_word(c)).count()
}

/// The end of the word that holds `pos`. If there is no such word, `pos`.
pub fn word_end(text: &Rope, pos: usize) -> usize {
    let pos = pos.min(text.len_chars());
    pos + text.chars_at(pos).take_while(|&c| is_word(c)).count()
}

/// The range of `obj` at `pos`. `count` selects more words, sentences or
/// paragraphs, or an outer pair or tag.
pub fn select(
    text: &Rope,
    pos: usize,
    obj: TextObject,
    inner: bool,
    count: usize,
) -> Option<ObjectRange> {
    if text.len_chars() == 0 {
        return None;
    }
    let pos = pos.min(text.len_chars() - 1);
    let count = count.max(1);
    let (start, end) = match obj {
        TextObject::Word { big } => words(text, pos, big, inner, count)?,
        TextObject::Sentence => sentence(text, pos, inner),
        TextObject::Paragraph => return Some(paragraph(text, pos, inner, count)),
        TextObject::Pair { open, close } => pair(text, pos, open, close, inner, count)?,
        TextObject::Quote(q) => quote(text, pos, q, inner)?,
        TextObject::Tag => tag(text, pos, inner, count)?,
        TextObject::Syntax(_) => return None,
    };
    (start < end || inner).then_some(ObjectRange {
        start,
        end,
        linewise: false,
    })
}

/// The class of the char at `pos`, with line breaks as blanks.
fn class_at(text: &Rope, pos: usize, big: bool) -> CharClass {
    char_class(text.char(pos), big)
}

/// The run of chars of the same class as `pos`, inside its line.
fn run(text: &Rope, pos: usize, big: bool) -> (usize, usize) {
    let line = line_bounds(text, text.char_to_line(pos));
    if pos >= line.end {
        return (pos, pos);
    }
    let class = class_at(text, pos, big);
    let mut start = pos;
    while start > line.start && class_at(text, start - 1, big) == class {
        start -= 1;
    }
    let mut end = pos + 1;
    while end < line.end && class_at(text, end, big) == class {
        end += 1;
    }
    (start, end)
}

fn is_space_at(text: &Rope, pos: usize) -> bool {
    pos < text.len_chars() && matches!(char_class(text.char(pos), false), CharClass::Space)
}

/// `iw`, `aw` and the WORD forms.
fn words(text: &Rope, pos: usize, big: bool, inner: bool, count: usize) -> Option<(usize, usize)> {
    let (start, mut end) = run(text, pos, big);
    if start == end {
        return None;
    }
    let line_end = line_end_char(text, text.char_to_line(pos));
    if inner {
        for _ in 1..count {
            if end >= line_end {
                break;
            }
            end = run(text, end, big).1;
        }
        return Some((start, end));
    }
    let on_space = is_space_at(text, pos);
    let mut start = start;
    for i in 0..count {
        if end >= line_end {
            break;
        }
        end = run(text, end, big).1;
        if i == 0 && !on_space && !is_space_at(text, end - 1) {
            end = run(text, start, big).1;
            break;
        }
        if !on_space && i + 1 < count && end < line_end {
            end = run(text, end, big).1;
        }
    }
    if !on_space && !is_space_at(text, end - 1) {
        let line_start = text.line_to_char(text.char_to_line(pos));
        while start > line_start && is_space_at(text, start - 1) {
            start -= 1;
        }
    }
    Some((start, end))
}

/// `is`, `as`: from after the previous sentence end to the next `.`, `!`
/// or `?` (with it). A blank line also ends a sentence.
fn sentence(text: &Rope, pos: usize, inner: bool) -> (usize, usize) {
    let is_end = |i: usize| matches!(text.char(i), '.' | '!' | '?');
    let blank_line = |i: usize| text.char(i) == '\n' && (i == 0 || text.char(i - 1) == '\n');
    let mut start = pos;
    while start > 0 && !(is_end(start - 1) && is_space_at(text, start)) && !blank_line(start - 1) {
        start -= 1;
    }
    while start < pos && (is_space_at(text, start) || text.char(start) == '\n') {
        start += 1;
    }
    let len = text.len_chars();
    let mut end = pos;
    while end < len && !is_end(end) && !blank_line(end) {
        end += 1;
    }
    let mut end = (end + 1).min(len);
    if !inner {
        while end < len && is_space_at(text, end) {
            end += 1;
        }
    }
    (start, end)
}

/// `ip`, `ap`: whole lines.
fn paragraph(text: &Rope, pos: usize, inner: bool, count: usize) -> ObjectRange {
    let last = last_line(text);
    let blank = |line: usize| line_len_no_eol(text, line) == 0;
    let line = visible_line(text, pos);
    let mut first = line;
    while first > 0 && blank(first - 1) == blank(line) {
        first -= 1;
    }
    let mut end_line = line;
    let blocks = if inner { count } else { count * 2 };
    for i in 0..blocks {
        if i > 0 {
            if end_line >= last {
                break;
            }
            end_line += 1;
        }
        while end_line < last && blank(end_line + 1) == blank(end_line) {
            end_line += 1;
        }
    }
    ObjectRange {
        start: text.line_to_char(first),
        end: next_line_start(text, end_line),
        linewise: true,
    }
}

/// A bracket pair around `pos` (the `count`-th level), or the first pair
/// after `pos` on the line.
fn pair(
    text: &Rope,
    pos: usize,
    open: char,
    close: char,
    inner: bool,
    count: usize,
) -> Option<(usize, usize)> {
    let (o, c) = enclosing_pair(text, pos, open, close, count)
        .or_else(|| pair_ahead(text, pos, open, close))?;
    if !inner {
        return Some((o, c + 1));
    }
    let mut start = o + 1;
    let mut end = c;
    if text.get_char(start) == Some('\n') {
        start += 1;
    }
    let close_line = text.char_to_line(c);
    let close_line_start = text.line_to_char(close_line);
    let only_blanks = indent_end(text, close_line) >= c;
    if close_line > text.char_to_line(o) && only_blanks && close_line_start >= start {
        end = close_line_start;
    }
    Some((start.min(end), end))
}

/// The open and close positions of the `count`-th pair that contains `pos`.
fn enclosing_pair(
    text: &Rope,
    pos: usize,
    open: char,
    close: char,
    count: usize,
) -> Option<(usize, usize)> {
    let mut from = pos;
    let mut found = None;
    for _ in 0..count {
        let o = if text.char(from) == open && found.is_none() {
            from
        } else {
            find_open(text, from, open, close)?
        };
        let c = find_close(text, o, open, close)?;
        found = Some((o, c));
        from = o;
    }
    found
}

/// The unmatched `open` before `pos`.
fn find_open(text: &Rope, pos: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = pos;
    if text.char(i) == close {
        depth = 0;
    }
    while i > 0 {
        i -= 1;
        match text.char(i) {
            c if c == close => depth += 1,
            c if c == open && depth == 0 => return Some(i),
            c if c == open => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The `close` that matches the `open` at `o`.
fn find_close(text: &Rope, o: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in text.chars_at(o + 1).enumerate() {
        if c == open {
            depth += 1;
        } else if c == close {
            if depth == 0 {
                return Some(o + 1 + i);
            }
            depth -= 1;
        }
    }
    None
}

/// The first `open` after `pos` on its line, and its match.
fn pair_ahead(text: &Rope, pos: usize, open: char, close: char) -> Option<(usize, usize)> {
    let line_end = line_end_char(text, text.char_to_line(pos));
    let o = (pos..line_end).find(|&i| text.char(i) == open)?;
    Some((o, find_close(text, o, open, close)?))
}

/// The quotes on the line of `pos`, pairs from the left, escaped quotes
/// (`\"`) skipped. Inner: between the quotes. Around: with the quotes and
/// the trailing white space (or the leading white space if none follows).
fn quote(text: &Rope, pos: usize, q: char, inner: bool) -> Option<(usize, usize)> {
    let line = line_bounds(text, text.char_to_line(pos));
    let quotes: Vec<usize> = line
        .clone()
        .filter(|&i| text.char(i) == q && (i == line.start || text.char(i - 1) != '\\'))
        .collect();
    let (o, c) = quotes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[o, c]| (o, c))
        .find(|&(o, c)| o <= pos && pos <= c)
        .or_else(|| {
            quotes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&[o, c]| (o, c))
                .find(|&(o, _)| o > pos)
        })?;
    if inner {
        return Some((o + 1, c));
    }
    let mut end = c + 1;
    let mut start = o;
    if end < line.end && is_space_at(text, end) {
        while end < line.end && is_space_at(text, end) {
            end += 1;
        }
    } else {
        while start > line.start && is_space_at(text, start - 1) {
            start -= 1;
        }
    }
    Some((start, end))
}

/// One tag: `<name …>`, `</name>`, or `<name …/>`.
struct Tag {
    start: usize,
    end: usize,
    name: String,
    closing: bool,
    self_closing: bool,
}

/// The `count`-th tag pair around `pos`.
fn tag(text: &Rope, pos: usize, inner: bool, count: usize) -> Option<(usize, usize)> {
    let mut stack: Vec<Tag> = Vec::new();
    let mut pairs = Vec::new();
    for t in scan_tags(text) {
        if t.self_closing {
            continue;
        }
        if !t.closing {
            stack.push(t);
        } else if let Some(i) = stack.iter().rposition(|o| o.name == t.name) {
            let open = stack.remove(i);
            stack.truncate(i);
            pairs.push((open.start, open.end, t.start, t.end));
        }
    }
    let mut around: Vec<_> = pairs
        .into_iter()
        .filter(|&(os, _, _, ce)| os <= pos && pos < ce)
        .collect();
    around.sort_by_key(|&(os, _, _, ce)| ce - os);
    let &(os, oe, cs, ce) = around.get(count - 1)?;
    Some(if inner { (oe, cs) } else { (os, ce) })
}

/// All tags in the text, in order.
fn scan_tags(text: &Rope) -> Vec<Tag> {
    let s: Vec<char> = text.chars().collect();
    let mut tags = Vec::new();
    let mut i = 0;
    while i < s.len() {
        if s[i] == '<'
            && let Some(close) = s[i..].iter().position(|&c| c == '>').map(|p| i + p)
        {
            let body: String = s[i + 1..close].iter().collect();
            let closing = body.starts_with('/');
            let name: String = body
                .trim_start_matches('/')
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '-' || *c == ':')
                .collect();
            if !name.is_empty() {
                tags.push(Tag {
                    start: i,
                    end: close + 1,
                    name,
                    closing,
                    self_closing: body.ends_with('/'),
                });
            }
            i = close + 1;
        } else {
            i += 1;
        }
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_at_takes_the_word_at_or_after_the_position() {
        let text = Rope::from_str("a_1 (日本)\nx");
        assert_eq!(word_at(&text, 1), Some(0..3));
        assert_eq!(word_at(&text, 3), Some(5..7), "the next word");
        assert_eq!(word_at(&text, 7), None, "not the word on the next line");
        assert_eq!(word_at(&text, 9), Some(9..10));
        assert_eq!(word_at(&text, 10), None, "the end of the text");
        assert_eq!(word_at(&Rope::new(), 0), None);
    }

    #[test]
    fn a_word_starts_before_a_position_at_its_end() {
        let text = Rope::from_str("let foo = 1");
        assert_eq!(word_start(&text, 7), 4);
        assert_eq!(word_end(&text, 7), 7);
        assert_eq!(word_end(&text, 5), 7);
        assert_eq!((word_start(&text, 8), word_end(&text, 8)), (8, 8));
        assert_eq!((word_start(&text, 99), word_end(&text, 99)), (10, 11));
    }
}
