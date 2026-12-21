//! Pure `.editorconfig` parser, glob matcher and property resolver.
//!
//! This module does no file I/O. The editor layer reads `.editorconfig`
//! files from ancestor directories, calls [`parse`] on each, and merges
//! them from farthest ancestor to nearest with [`resolve`].

use ropey::Rope;

use crate::core::changeset::Edit;
use crate::core::line_ending::LineEnding;
use crate::core::position::line_len_no_eol;

/// The `.editorconfig` spec ignores section headers longer than 4096 bytes.
const MAX_SECTION_LEN: usize = 4096;

/// The `indent_style` property.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndentStyle {
    /// Use spaces (`indent_style = space`).
    Space,
    /// Use tab chars (`indent_style = tab`).
    Tab,
}

/// The `indent_size` property.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndentSize {
    /// A fixed number of columns (`indent_size = 2`).
    Spaces(usize),
    /// Follow `tab_width` (`indent_size = tab`).
    Tab,
}

/// The `charset` property.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Charset {
    /// UTF-8 without a byte order mark.
    Utf8,
    /// UTF-8 with a byte order mark.
    Utf8Bom,
    /// ISO-8859-1.
    Latin1,
    /// UTF-16 big-endian.
    Utf16Be,
    /// UTF-16 little-endian.
    Utf16Le,
}

impl Charset {
    /// True if vibi can read and write this charset natively.
    pub fn is_utf8(self) -> bool {
        matches!(self, Self::Utf8 | Self::Utf8Bom)
    }

    /// The canonical `.editorconfig` name of this charset.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Utf8Bom => "utf-8-bom",
            Self::Latin1 => "latin1",
            Self::Utf16Be => "utf-16be",
            Self::Utf16Le => "utf-16le",
        }
    }
}

/// Resolved `.editorconfig` properties for one document.
///
/// Each field is `None` when no matching section sets it, or when a
/// closer section resets it with `unset`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorConfig {
    /// `indent_style`: spaces or tabs.
    pub indent_style: Option<IndentStyle>,
    /// `indent_size`: columns per indent level, or `Tab` to follow `tab_width`.
    pub indent_size: Option<IndentSize>,
    /// `tab_width`: columns per tab stop.
    pub tab_width: Option<usize>,
    /// `end_of_line`: line break written on save.
    pub end_of_line: Option<LineEnding>,
    /// `charset`: character encoding declared by `.editorconfig`.
    pub charset: Option<Charset>,
    /// `trim_trailing_whitespace`: remove trailing spaces and tabs on save.
    pub trim_trailing_whitespace: Option<bool>,
    /// `insert_final_newline`: ensure or omit a final newline on save.
    pub insert_final_newline: Option<bool>,
    /// `max_line_length`: maximum line length, or `None` when unset or `off`.
    pub max_line_length: Option<usize>,
}

impl EditorConfig {
    /// True if no property is set.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Effective `expand_tab`, falling back to `default`.
    pub fn effective_expand_tab(&self, default: bool) -> bool {
        match self.indent_style {
            Some(IndentStyle::Space) => true,
            Some(IndentStyle::Tab) => false,
            None => default,
        }
    }

    /// Effective display width of a tab stop, falling back to `default`.
    ///
    /// Per the `.editorconfig` spec, `tab_width` defaults to numeric
    /// `indent_size` when `tab_width` is not set explicitly.
    pub fn effective_tab_width(&self, default: usize) -> usize {
        let width = self.tab_width.or(match self.indent_size {
            Some(IndentSize::Spaces(n)) => Some(n),
            Some(IndentSize::Tab) | None => None,
        });
        width.unwrap_or(default).max(1)
    }

    /// Effective width of one indent level, falling back to `default`.
    ///
    /// When `indent_size = tab` (or `indent_style = tab` with no
    /// `indent_size`), this follows the effective `tab_width`.
    pub fn effective_indent_size(&self, default: usize) -> usize {
        let size = match self.indent_size {
            Some(IndentSize::Spaces(n)) => Some(n),
            Some(IndentSize::Tab) => Some(self.tab_width.unwrap_or(default)),
            None if self.indent_style == Some(IndentStyle::Tab) => {
                Some(self.tab_width.unwrap_or(default))
            }
            None => None,
        };
        size.unwrap_or(default).max(1)
    }
}

/// One parsed `.editorconfig` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// True if the preamble has `root = true`.
    pub root: bool,
    /// Sections in top-to-bottom file order.
    pub sections: Vec<Section>,
}

/// One `[pattern]` section in a `.editorconfig` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// The glob pattern inside `[...]`.
    pub pattern: String,
    /// Property `(key, value)` pairs with ASCII-lowercased keys.
    pub pairs: Vec<(String, String)>,
}

/// Parse the text of one `.editorconfig` file.
pub fn parse(text: &str) -> File {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut state = ParseState::default();
    for raw in text.lines() {
        state.feed_line(raw.trim());
    }
    state.finish()
}

#[derive(Default)]
struct ParseState {
    root: bool,
    in_section: bool,
    sections: Vec<Section>,
    current: Option<Section>,
}

impl ParseState {
    fn feed_line(&mut self, line: &str) {
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            return;
        }
        if let Some(pat) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if let Some(sec) = self.current.take() {
                self.sections.push(sec);
            }
            self.in_section = true;
            if !pat.is_empty() && pat.len() <= MAX_SECTION_LEN {
                self.current = Some(Section {
                    pattern: pat.to_string(),
                    pairs: Vec::new(),
                });
            }
            return;
        }
        let Some((k, v)) = line.split_once('=') else {
            return;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        if !self.in_section {
            if key == "root" && val.eq_ignore_ascii_case("true") {
                self.root = true;
            } else if key == "root" && val.eq_ignore_ascii_case("false") {
                self.root = false;
            }
        } else if let Some(sec) = &mut self.current
            && !key.is_empty()
        {
            sec.pairs.push((key, val.to_string()));
        }
    }

    fn finish(mut self) -> File {
        if let Some(sec) = self.current {
            self.sections.push(sec);
        }
        File {
            root: self.root,
            sections: self.sections,
        }
    }
}

/// Resolve properties for a file from ancestor `.editorconfig` files.
///
/// Pass `(rel_path, file)` pairs ordered from farthest ancestor to
/// nearest, where `rel_path` is the file's `/`-separated path relative
/// to that `.editorconfig` directory.
pub fn resolve(entries: &[(&str, &File)]) -> EditorConfig {
    let mut cfg = EditorConfig::default();
    for &(rel_path, file) in entries {
        for section in &file.sections {
            if glob_matches(&section.pattern, rel_path) {
                for (key, value) in &section.pairs {
                    apply_pair(&mut cfg, key, value);
                }
            }
        }
    }
    cfg
}

/// Apply one normalized `(key, value)` property to `cfg`.
fn apply_pair(cfg: &mut EditorConfig, key: &str, value: &str) {
    let val = value.to_ascii_lowercase();
    match key {
        "indent_style" => match val.as_str() {
            "unset" => cfg.indent_style = None,
            "space" => cfg.indent_style = Some(IndentStyle::Space),
            "tab" => cfg.indent_style = Some(IndentStyle::Tab),
            _ => {}
        },
        "indent_size" => match val.as_str() {
            "unset" => cfg.indent_size = None,
            "tab" => cfg.indent_size = Some(IndentSize::Tab),
            other => {
                if let Some(n) = parse_positive(other) {
                    cfg.indent_size = Some(IndentSize::Spaces(n));
                }
            }
        },
        "tab_width" => apply_positive(&mut cfg.tab_width, &val, false),
        "end_of_line" => apply_line_ending(&mut cfg.end_of_line, &val),
        "charset" => apply_charset(&mut cfg.charset, &val),
        "trim_trailing_whitespace" => apply_bool(&mut cfg.trim_trailing_whitespace, &val),
        "insert_final_newline" => apply_bool(&mut cfg.insert_final_newline, &val),
        "max_line_length" => apply_positive(&mut cfg.max_line_length, &val, true),
        _ => {}
    }
}

fn parse_positive(s: &str) -> Option<usize> {
    s.parse::<usize>().ok().filter(|&n| n > 0)
}

fn apply_positive(slot: &mut Option<usize>, val: &str, allow_off: bool) {
    if val == "unset" || (allow_off && val == "off") {
        *slot = None;
    } else if let Some(n) = parse_positive(val) {
        *slot = Some(n);
    }
}

fn apply_bool(slot: &mut Option<bool>, val: &str) {
    match val {
        "unset" => *slot = None,
        "true" => *slot = Some(true),
        "false" => *slot = Some(false),
        _ => {}
    }
}

fn apply_line_ending(slot: &mut Option<LineEnding>, val: &str) {
    match val {
        "unset" => *slot = None,
        "lf" => *slot = Some(LineEnding::Lf),
        "crlf" => *slot = Some(LineEnding::Crlf),
        "cr" => *slot = Some(LineEnding::Cr),
        _ => {}
    }
}

fn apply_charset(slot: &mut Option<Charset>, val: &str) {
    match val {
        "unset" => *slot = None,
        "utf-8" => *slot = Some(Charset::Utf8),
        "utf-8-bom" => *slot = Some(Charset::Utf8Bom),
        "latin1" => *slot = Some(Charset::Latin1),
        "utf-16be" => *slot = Some(Charset::Utf16Be),
        "utf-16le" => *slot = Some(Charset::Utf16Le),
        _ => {}
    }
}

/// One element of a parsed `.editorconfig` glob pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Literal(char),
    AnyChar,
    Star,
    DoubleStar,
    DoubleStarSlash,
    CharClass(CharClass),
    Group(Vec<Vec<Token>>),
    IntRange(i64, i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CharClass {
    negated: bool,
    items: Vec<ClassItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClassItem {
    Single(char),
    Range(char, char),
}

impl CharClass {
    fn matches(&self, c: char) -> bool {
        let hit = self.items.iter().any(|item| match *item {
            ClassItem::Single(x) => c == x,
            ClassItem::Range(a, b) => (a..=b).contains(&c),
        });
        if self.negated { !hit } else { hit }
    }
}

/// Return true if `.editorconfig` section `pattern` matches `rel_path`.
///
/// `rel_path` is `/`-separated and relative to the `.editorconfig`
/// directory (with no leading `/`).
pub fn glob_matches(pattern: &str, rel_path: &str) -> bool {
    let rel_path = rel_path.strip_prefix('/').unwrap_or(rel_path);
    let tokens = parse_glob(pattern);
    let text: Vec<char> = rel_path.chars().collect();
    match_tokens(&tokens, &text)
}

/// Parse an `.editorconfig` glob pattern, applying the slash anchoring rule.
fn parse_glob(pattern: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let body = if pattern.contains('/') {
        pattern.strip_prefix('/').unwrap_or(pattern)
    } else {
        out.push(Token::DoubleStarSlash);
        pattern
    };
    let chars: Vec<char> = body.chars().collect();
    let mut pos = 0;
    out.extend(parse_seq(&chars, &mut pos, false));
    out
}

/// Parse glob tokens until end of input (or `,` / `}` inside braces).
fn parse_seq(chars: &[char], pos: &mut usize, in_brace: bool) -> Vec<Token> {
    let mut out = Vec::new();
    while *pos < chars.len() {
        let c = chars[*pos];
        if in_brace && (c == ',' || c == '}') {
            break;
        }
        match c {
            '\\' => parse_escape(chars, pos, &mut out),
            '?' => {
                out.push(Token::AnyChar);
                *pos += 1;
            }
            '*' => parse_star(chars, pos, &mut out),
            '[' => push_or_literal(
                parse_class(chars, *pos).map(|(cls, n)| (Token::CharClass(cls), n)),
                '[',
                pos,
                &mut out,
            ),
            '{' => push_or_literal(parse_brace(chars, *pos), '{', pos, &mut out),
            other => {
                out.push(Token::Literal(other));
                *pos += 1;
            }
        }
    }
    out
}

fn push_or_literal(
    parsed: Option<(Token, usize)>,
    fallback: char,
    pos: &mut usize,
    out: &mut Vec<Token>,
) {
    if let Some((tok, next)) = parsed {
        out.push(tok);
        *pos = next;
    } else {
        out.push(Token::Literal(fallback));
        *pos += 1;
    }
}

fn parse_escape(chars: &[char], pos: &mut usize, out: &mut Vec<Token>) {
    if let Some(&next) = chars.get(*pos + 1) {
        out.push(Token::Literal(next));
        *pos += 2;
    } else {
        out.push(Token::Literal('\\'));
        *pos += 1;
    }
}

fn parse_star(chars: &[char], pos: &mut usize, out: &mut Vec<Token>) {
    if chars.get(*pos + 1) != Some(&'*') {
        *pos += 1;
        if out.last() != Some(&Token::Star) {
            out.push(Token::Star);
        }
        return;
    }
    while chars.get(*pos) == Some(&'*') {
        *pos += 1;
    }
    let at_dir_boundary = out.is_empty()
        || matches!(
            out.last(),
            Some(Token::Literal('/') | Token::DoubleStarSlash)
        );
    if at_dir_boundary && chars.get(*pos) == Some(&'/') {
        *pos += 1;
        if out.last() != Some(&Token::DoubleStarSlash) {
            out.push(Token::DoubleStarSlash);
        }
    } else if out.last() != Some(&Token::DoubleStar) {
        out.push(Token::DoubleStar);
    }
}

fn parse_class(chars: &[char], start: usize) -> Option<(CharClass, usize)> {
    let mut i = start + 1;
    let negated = chars.get(i) == Some(&'!');
    if negated {
        i += 1;
    }
    let mut items = Vec::new();
    while i < chars.len() {
        if chars[i] == ']' && !items.is_empty() {
            return Some((CharClass { negated, items }, i + 1));
        }
        let first = read_class_char(chars, &mut i)?;
        if chars.get(i) == Some(&'-') && chars.get(i + 1).is_some_and(|&c| c != ']') {
            i += 1;
            let last = read_class_char(chars, &mut i)?;
            if first <= last {
                items.push(ClassItem::Range(first, last));
            }
        } else {
            items.push(ClassItem::Single(first));
        }
    }
    None
}

fn read_class_char(chars: &[char], pos: &mut usize) -> Option<char> {
    let c = *chars.get(*pos)?;
    if c == '\\'
        && let Some(&escaped) = chars.get(*pos + 1)
    {
        *pos += 2;
        return Some(escaped);
    }
    *pos += 1;
    Some(c)
}

fn parse_brace(chars: &[char], start: usize) -> Option<(Token, usize)> {
    if let Some(range) = parse_int_range(chars, start) {
        return Some(range);
    }
    let mut i = start + 1;
    let mut alts = Vec::new();
    loop {
        alts.push(parse_seq(chars, &mut i, true));
        match chars.get(i) {
            Some(&',') => i += 1,
            Some(&'}') => {
                i += 1;
                break;
            }
            _ => return None,
        }
    }
    if alts.len() == 1 {
        let mut lit = Vec::with_capacity(alts[0].len() + 2);
        lit.push(Token::Literal('{'));
        lit.extend(alts.remove(0));
        lit.push(Token::Literal('}'));
        return Some((Token::Group(vec![lit]), i));
    }
    Some((Token::Group(alts), i))
}

fn parse_int_range(chars: &[char], start: usize) -> Option<(Token, usize)> {
    let mut end = start + 1;
    while end < chars.len() && chars[end] != '}' {
        if matches!(chars[end], '{' | ',' | '\\') {
            return None;
        }
        end += 1;
    }
    if chars.get(end) != Some(&'}') {
        return None;
    }
    let inner: String = chars[start + 1..end].iter().collect();
    let (a, b) = inner.split_once("..")?;
    let lo = parse_int_literal(a)?;
    let hi = parse_int_literal(b)?;
    Some((Token::IntRange(lo.min(hi), lo.max(hi)), end + 1))
}

fn parse_int_literal(s: &str) -> Option<i64> {
    let digits = s.strip_prefix('-').unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<i64>().ok()
}

fn match_tokens(tokens: &[Token], text: &[char]) -> bool {
    let Some((first, rest)) = tokens.split_first() else {
        return text.is_empty();
    };
    match first {
        Token::Literal(c) => text.first() == Some(c) && match_tokens(rest, &text[1..]),
        Token::AnyChar => text.first().is_some_and(|&c| c != '/') && match_tokens(rest, &text[1..]),
        Token::CharClass(cls) => {
            text.first().is_some_and(|&c| c != '/' && cls.matches(c))
                && match_tokens(rest, &text[1..])
        }
        Token::Star => match_star(rest, text),
        Token::DoubleStar => (0..=text.len()).any(|i| match_tokens(rest, &text[i..])),
        Token::DoubleStarSlash => match_double_star_slash(rest, text),
        Token::Group(alts) => alts.iter().any(|alt| {
            let mut combined = Vec::with_capacity(alt.len() + rest.len());
            combined.extend_from_slice(alt);
            combined.extend_from_slice(rest);
            match_tokens(&combined, text)
        }),
        Token::IntRange(min, max) => match_int_range(*min, *max, rest, text),
    }
}

fn match_star(rest: &[Token], text: &[char]) -> bool {
    for i in 0..=text.len() {
        if match_tokens(rest, &text[i..]) {
            return true;
        }
        if text.get(i) == Some(&'/') {
            break;
        }
    }
    false
}

fn match_double_star_slash(rest: &[Token], text: &[char]) -> bool {
    if match_tokens(rest, text) {
        return true;
    }
    text.iter()
        .enumerate()
        .any(|(i, &c)| c == '/' && match_tokens(rest, &text[i + 1..]))
}

fn match_int_range(min: i64, max: i64, rest: &[Token], text: &[char]) -> bool {
    let neg = text.first() == Some(&'-');
    let digit_start = usize::from(neg);
    let mut end = digit_start;
    while end < text.len() && text[end].is_ascii_digit() {
        end += 1;
    }
    for k in digit_start + 1..=end {
        let digits = &text[digit_start..k];
        if digits.len() > 1 && digits[0] == '0' {
            break;
        }
        if neg && digits == ['0'] {
            continue;
        }
        let s: String = text[..k].iter().collect();
        if let Ok(n) = s.parse::<i64>()
            && (min..=max).contains(&n)
            && match_tokens(rest, &text[k..])
        {
            return true;
        }
    }
    false
}

/// Remove trailing ASCII spaces and tabs before each newline and at EOF.
pub fn trim_trailing_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for chunk in text.split_inclusive('\n') {
        if let Some(line) = chunk.strip_suffix('\n') {
            out.push_str(line.trim_end_matches([' ', '\t']));
            out.push('\n');
        } else {
            out.push_str(chunk.trim_end_matches([' ', '\t']));
        }
    }
    out
}

/// Return minimal edits that remove trailing ASCII spaces and tabs from
/// every line of `text`. Returns an empty vector when nothing changes.
pub fn trim_trailing_edits(text: &Rope) -> Vec<Edit> {
    let mut edits = Vec::new();
    for line in 0..text.len_lines() {
        let len = line_len_no_eol(text, line);
        if len == 0 {
            continue;
        }
        let line_start = text.line_to_char(line);
        let mut keep = len;
        while keep > 0 && matches!(text.char(line_start + keep - 1), ' ' | '\t') {
            keep -= 1;
        }
        if keep < len {
            edits.push(Edit {
                start: line_start + keep,
                end: line_start + len,
                text: None,
            });
        }
    }
    edits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_comments_preamble_root_and_sections() {
        let src = "\u{feff}\
# top comment
; semicolon comment
ROOT = TRUE

[*.rs]
indent_style = space
INDENT_SIZE = 4
# comment inside section
trim_trailing_whitespace = True

[Makefile]
indent_style = tab
root = false
";
        let file = parse(src);
        assert!(file.root);
        assert_eq!(file.sections.len(), 2);
        assert_eq!(file.sections[0].pattern, "*.rs");
        assert_eq!(file.sections[1].pattern, "Makefile");
    }

    #[test]
    fn root_inside_section_does_not_set_file_root() {
        let file = parse("[*]\nroot = true\n");
        assert!(!file.root);
    }

    #[test]
    fn glob_wildcards_and_path_rules() {
        assert!(glob_matches("*.rs", "main.rs"));
        assert!(glob_matches("*.rs", "src/main.rs"));
        assert!(!glob_matches("*.rs", "src/main.rsx"));

        assert!(glob_matches("/main.rs", "main.rs"));
        assert!(!glob_matches("/main.rs", "src/main.rs"));

        assert!(glob_matches("src/*.rs", "src/main.rs"));
        assert!(!glob_matches("src/*.rs", "a/src/main.rs"));
        assert!(!glob_matches("src/*.rs", "src/sub/main.rs"));

        assert!(glob_matches("**/*.md", "README.md"));
        assert!(glob_matches("**/*.md", "docs/guide.md"));
        assert!(glob_matches("**/*.md", "a/b/c.md"));
        assert!(!glob_matches("**/*.md", "docs/guide.txt"));

        assert!(glob_matches("a/**/b", "a/b"));
        assert!(glob_matches("a/**/b", "a/x/b"));
        assert!(glob_matches("a/**/b", "a/x/y/b"));
        assert!(!glob_matches("a/**/b", "ax/b"));

        assert!(glob_matches("a**/b", "a/b"));
        assert!(glob_matches("a**/b", "ax/b"));
        assert!(glob_matches("a**/b", "a/x/b"));
        assert!(!glob_matches("a**/b", "ab"));

        assert!(glob_matches("?.txt", "a.txt"));
        assert!(!glob_matches("?.txt", "ab.txt"));
        assert!(!glob_matches("a?b", "a/b"));
    }

    #[test]
    fn glob_char_classes_braces_ranges_and_escapes() {
        assert!(glob_matches("[ab].txt", "a.txt"));
        assert!(glob_matches("[ab].txt", "b.txt"));
        assert!(!glob_matches("[ab].txt", "c.txt"));

        assert!(glob_matches("[!ab].txt", "c.txt"));
        assert!(!glob_matches("[!ab].txt", "a.txt"));
        assert!(!glob_matches("[!a]", "/"));

        assert!(glob_matches("[a-c].txt", "b.txt"));
        assert!(!glob_matches("[a-c].txt", "d.txt"));

        assert!(glob_matches("*.{js,ts}", "app.js"));
        assert!(glob_matches("*.{js,ts}", "dir/app.ts"));
        assert!(!glob_matches("*.{js,ts}", "app.rs"));

        assert!(glob_matches("*.{js,{ts,tsx}}", "a.tsx"));
        assert!(glob_matches("foo{,.bak}", "foo"));
        assert!(glob_matches("foo{,.bak}", "foo.bak"));
        assert!(glob_matches("{single}", "{single}"));
        assert!(!glob_matches("{single}", "single"));
        assert!(glob_matches("{a,{b}}", "{b}"));

        assert!(glob_matches("{1..3}.txt", "1.txt"));
        assert!(glob_matches("{1..3}.txt", "2.txt"));
        assert!(glob_matches("{1..3}.txt", "3.txt"));
        assert!(!glob_matches("{1..3}.txt", "0.txt"));
        assert!(!glob_matches("{1..3}.txt", "4.txt"));
        assert!(!glob_matches("{1..3}.txt", "12.txt"));
        assert!(glob_matches("{-2..1}", "-2"));
        assert!(glob_matches("{-2..1}", "0"));
        assert!(glob_matches("{-2..1}", "1"));
        assert!(!glob_matches("{-2..1}", "-0"));

        assert!(glob_matches(r"\*.txt", "*.txt"));
        assert!(!glob_matches(r"\*.txt", "a.txt"));
    }

    #[test]
    fn resolve_precedence_unset_and_all_properties() {
        let parent = parse(
            "root = true\n\
             [*]\n\
             indent_style = space\n\
             indent_size = 4\n\
             end_of_line = lf\n\
             insert_final_newline = true\n\
             trim_trailing_whitespace = true\n\
             max_line_length = 100\n\
             charset = utf-8\n",
        );
        let child = parse(
            "[*.{js,ts}]\n\
             indent_size = 2\n\
             end_of_line = crlf\n\
             max_line_length = off\n\
             trim_trailing_whitespace = unset\n\
             charset = utf-8-bom\n",
        );
        let cfg = resolve(&[("web/app.ts", &parent), ("app.ts", &child)]);
        assert_eq!(cfg.indent_style, Some(IndentStyle::Space));
        assert_eq!(cfg.indent_size, Some(IndentSize::Spaces(2)));
        assert_eq!(cfg.tab_width, None);
        assert_eq!(cfg.effective_tab_width(4), 2);
        assert_eq!(cfg.effective_indent_size(4), 2);
        assert!(cfg.effective_expand_tab(false));
        assert_eq!(cfg.end_of_line, Some(LineEnding::Crlf));
        assert_eq!(cfg.insert_final_newline, Some(true));
        assert_eq!(cfg.trim_trailing_whitespace, None);
        assert_eq!(cfg.max_line_length, None);
        assert_eq!(cfg.charset, Some(Charset::Utf8Bom));
    }

    #[test]
    fn indent_size_tab_and_tab_width_fallbacks() {
        let file = parse(
            "[*.go]\n\
             indent_style = tab\n\
             indent_size = tab\n\
             [*.c]\n\
             indent_style = tab\n\
             indent_size = tab\n\
             tab_width = 8\n\
             [*.py]\n\
             indent_style = space\n\
             indent_size = 2\n\
             tab_width = 8\n",
        );
        let go = resolve(&[("main.go", &file)]);
        assert!(!go.effective_expand_tab(true));
        assert_eq!(go.effective_tab_width(4), 4);
        assert_eq!(go.effective_indent_size(4), 4);

        let c = resolve(&[("main.c", &file)]);
        assert!(!c.effective_expand_tab(true));
        assert_eq!(c.effective_tab_width(4), 8);
        assert_eq!(c.effective_indent_size(4), 8);

        let py = resolve(&[("main.py", &file)]);
        assert!(py.effective_expand_tab(false));
        assert_eq!(py.effective_tab_width(4), 8);
        assert_eq!(py.effective_indent_size(4), 2);
    }

    #[test]
    fn trim_trailing_whitespace_str_and_rope_edits() {
        assert_eq!(trim_trailing_whitespace("a  \nb\t \n   \nc  "), "a\nb\n\nc");
        assert_eq!(trim_trailing_whitespace(""), "");

        let mut rope = Rope::from_str("a  \nb\t \n   \nc  ");
        let edits = trim_trailing_edits(&rope);
        assert_eq!(edits.len(), 4);
        let cs = crate::core::changeset::ChangeSet::from_edits(rope.len_chars(), edits);
        cs.apply(&mut rope);
        assert_eq!(rope.to_string(), "a\nb\n\nc");

        let clean = Rope::from_str("a\nb\n");
        assert_eq!(trim_trailing_edits(&clean), Vec::new());
    }
}
