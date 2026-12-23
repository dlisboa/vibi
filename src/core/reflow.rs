//! Pure prose and comment reflow, plus insert-mode hard-wrap.
//!
//! Each line splits into four parts before its body:
//!
//! ```text
//!     ///   - item body text
//! └──┘└──┘└─┘└─┘└───────────┘
//! indent repeat inner list   body
//! ```
//!
//! - `indent`: leading spaces and tabs.
//! - `repeating`: comment or blockquote marker (`//`, `///`, `//!`, `#`, `--`,
//!   `>`), repeated on every wrapped line.
//! - `inner_indent`: spaces or tabs between `repeating` and the list marker or
//!   body.
//! - `list_marker`: one-shot Markdown list prefix (`- `, `* `, `+ `, `1. `,
//!   `1) `), replaced by equal-width spaces on continuation lines.
//!
//! Display widths come from `core::grapheme::grapheme_width`, so tabs, CJK
//! wide chars, emoji and combining marks are measured in screen cells.

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

use super::changeset::Edit;
use super::grapheme::grapheme_width;
use super::position::{last_line, line_end_char};

/// Default wrap width for explicit `:reflow` and `gq` when `Options::text_width`
/// is `None`.
pub const DEFAULT_TEXT_WIDTH: usize = 80;

/// Settings for reflow and insert-mode hard-wrap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReflowConfig {
    /// Maximum display width per line, in screen cells.
    pub width: usize,
    /// Display width of a tab stop, in screen cells.
    pub tab_width: usize,
    /// True for Markdown documents, where `#` starts a heading instead of a
    /// comment.
    pub markdown: bool,
}

/// The parsed prefix and body of one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinePrefix {
    /// Leading spaces and tabs.
    pub indent: String,
    /// Comment or blockquote marker repeated on each wrapped line.
    pub repeating: String,
    /// Spaces or tabs after `repeating` before the list marker or body.
    pub inner_indent: String,
    /// Markdown list marker on the first line only (`- `, `* `, `+ `, `1. `).
    pub list_marker: String,
    /// Remaining text after the prefix.
    pub body: String,
}

impl LinePrefix {
    /// Full prefix of the first line of a paragraph or list item.
    pub fn first_prefix(&self) -> String {
        format!(
            "{}{}{}{}",
            self.indent, self.repeating, self.inner_indent, self.list_marker
        )
    }

    /// Prefix for wrapped continuation lines. List markers become spaces of
    /// the same display width.
    pub fn continuation_prefix(&self, tab_width: usize) -> String {
        let base = format!("{}{}{}", self.indent, self.repeating, self.inner_indent);
        if self.list_marker.is_empty() {
            return base;
        }
        let base_w = str_display_width(&base, tab_width, 0);
        let pad = str_display_width(&self.list_marker, tab_width, base_w);
        format!("{base}{}", " ".repeat(pad))
    }

    /// True if the line carries a comment or blockquote prefix.
    pub fn is_comment_or_quote(&self) -> bool {
        !self.repeating.is_empty()
    }

    /// True if the line starts a list item.
    pub fn is_list(&self) -> bool {
        !self.list_marker.is_empty()
    }

    /// True if the body has no non-whitespace characters.
    pub fn is_empty_body(&self) -> bool {
        self.body.trim().is_empty()
    }
}

/// Display width of `s` when rendered starting at column `start_col`.
pub fn str_display_width(s: &str, tab_width: usize, start_col: usize) -> usize {
    let mut col = start_col;
    for g in s.graphemes(true) {
        col += grapheme_width(g, tab_width, col);
    }
    col - start_col
}

/// Split `line` into its indentation, repeating prefix, list marker and body.
pub fn parse_prefix(line: &str, markdown: bool) -> LinePrefix {
    let (indent, rest) = split_leading_blanks(line);
    let (repeating, after_repeat) = match match_repeating_prefix(rest, markdown) {
        Some(rep) => (rep, &rest[rep.len()..]),
        None => ("", rest),
    };
    let (inner_indent, after_inner) = if repeating.is_empty() {
        ("", after_repeat)
    } else {
        split_leading_blanks(after_repeat)
    };
    let (list_marker, body) = match match_list_marker(after_inner) {
        Some(marker) => (marker, &after_inner[marker.len()..]),
        None => ("", after_inner),
    };
    LinePrefix {
        indent: indent.to_string(),
        repeating: repeating.to_string(),
        inner_indent: inner_indent.to_string(),
        list_marker: list_marker.to_string(),
        body: body.to_string(),
    }
}

/// Reflow `lines` to `cfg.width`, preserving prefixes, blank lines, fences and
/// list boundaries.
pub fn reflow_lines(lines: &[&str], cfg: ReflowConfig) -> Vec<String> {
    let width = cfg.width.max(1);
    let mut out = Vec::new();
    let mut pending: Option<Paragraph> = None;
    let mut in_fence = false;

    for &raw in lines {
        let parsed = parse_prefix(raw, cfg.markdown);
        if is_fence(&parsed.body) {
            flush_paragraph(pending.take(), &mut out, width, cfg.tab_width);
            in_fence = !in_fence;
            out.push(raw.to_string());
            continue;
        }
        if in_fence || is_verbatim(raw, &parsed, cfg.markdown) {
            flush_paragraph(pending.take(), &mut out, width, cfg.tab_width);
            out.push(raw.to_string());
            continue;
        }
        push_parsed_line(&mut pending, &mut out, &parsed, width, cfg.tab_width);
    }
    flush_paragraph(pending.take(), &mut out, width, cfg.tab_width);
    out
}

/// Reflow a newline-delimited string `text` with `cfg`.
pub fn reflow_text(text: &str, cfg: ReflowConfig) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    reflow_lines(&lines, cfg).join("\n")
}

/// Find the inclusive `(first, last)` line bounds of the reflowable paragraph
/// or comment block around `line`. Returns `None` on blank, fenced or heading
/// lines.
pub fn paragraph_bounds(text: &Rope, line: usize, markdown: bool) -> Option<(usize, usize)> {
    let last_visible = last_line(text);
    let line = line.min(last_visible);
    let current = line_str(text, line);
    let parsed = parse_prefix(&current, markdown);
    if is_fence(&parsed.body) || is_verbatim(&current, &parsed, markdown) {
        return None;
    }
    let key = parsed.repeating.trim_end().to_string();
    let matches = |idx: usize| -> bool {
        let s = line_str(text, idx);
        let p = parse_prefix(&s, markdown);
        !is_fence(&p.body) && !is_verbatim(&s, &p, markdown) && p.repeating.trim_end() == key
    };
    let mut first = line;
    while first > 0 && matches(first - 1) {
        first -= 1;
    }
    let mut last = line;
    while last < last_visible && matches(last + 1) {
        last += 1;
    }
    Some((first, last))
}

/// Compute an insert-mode hard-wrap edit at `cursor_pos`, if the line up to
/// the cursor exceeds `cfg.width`.
///
/// When `comments_only` is true, only lines with a comment or blockquote
/// prefix wrap. Returns `None` if no wrap is needed or no word boundary exists
/// after the prefix.
pub fn auto_wrap_edit(
    text: &Rope,
    cursor_pos: usize,
    cfg: ReflowConfig,
    comments_only: bool,
) -> Option<Edit> {
    let width = cfg.width.max(1);
    let pos = cursor_pos.min(text.len_chars());
    let line = text.char_to_line(pos);
    let line_start = text.line_to_char(line);
    if pos <= line_start {
        return None;
    }
    let before = text.slice(line_start..pos).to_string();
    if str_display_width(&before, cfg.tab_width, 0) <= width {
        return None;
    }
    let parsed = parse_prefix(&before, cfg.markdown);
    if comments_only && !parsed.is_comment_or_quote() {
        return None;
    }
    if is_fence(&parsed.body) || is_verbatim(&before, &parsed, cfg.markdown) {
        return None;
    }
    let prefix_chars = parsed.first_prefix().chars().count();
    let (ws_start, ws_end) = find_wrap_break(&before, prefix_chars, width, cfg.tab_width)?;
    let cont = parsed.continuation_prefix(cfg.tab_width);
    Some(Edit {
        start: line_start + ws_start,
        end: line_start + ws_end,
        text: Some(format!("\n{cont}")),
    })
}

/// Pending words and prefixes for one paragraph being accumulated.
struct Paragraph {
    first_prefix: String,
    cont_prefix: String,
    words: Vec<String>,
}

/// Merge `parsed` into `pending` if it continues the paragraph; else flush and
/// start a new paragraph.
fn push_parsed_line(
    pending: &mut Option<Paragraph>,
    out: &mut Vec<String>,
    parsed: &LinePrefix,
    width: usize,
    tab_width: usize,
) {
    let first = parsed.first_prefix();
    let continues = pending
        .as_ref()
        .is_some_and(|p| !parsed.is_list() && first == p.cont_prefix);
    if continues && let Some(p) = pending.as_mut() {
        p.words
            .extend(parsed.body.split_whitespace().map(str::to_string));
        return;
    }
    flush_paragraph(pending.take(), out, width, tab_width);
    *pending = Some(Paragraph {
        first_prefix: first,
        cont_prefix: parsed.continuation_prefix(tab_width),
        words: parsed.body.split_whitespace().map(str::to_string).collect(),
    });
}

/// Wrap `pending` and append its lines to `out`.
fn flush_paragraph(
    pending: Option<Paragraph>,
    out: &mut Vec<String>,
    width: usize,
    tab_width: usize,
) {
    let Some(p) = pending else {
        return;
    };
    if p.words.is_empty() {
        return;
    }
    out.extend(wrap_words(
        &p.first_prefix,
        &p.cont_prefix,
        &p.words,
        width,
        tab_width,
    ));
}

/// Greedily pack `words` into lines of at most `width` display cells.
fn wrap_words(
    first_prefix: &str,
    cont_prefix: &str,
    words: &[String],
    width: usize,
    tab_width: usize,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::from(first_prefix);
    let mut col = str_display_width(first_prefix, tab_width, 0);
    let mut has_word = false;

    for word in words {
        let word_w = str_display_width(word, tab_width, col);
        if !has_word {
            line.push_str(word);
            col += word_w;
            has_word = true;
        } else if col + 1 + word_w <= width {
            line.push(' ');
            line.push_str(word);
            col += 1 + word_w;
        } else {
            out.push(line);
            line = String::from(cont_prefix);
            col = str_display_width(cont_prefix, tab_width, 0);
            line.push_str(word);
            col += str_display_width(word, tab_width, col);
        }
    }
    if has_word {
        out.push(line);
    }
    out
}

/// Find the whitespace char span `(start, end)` to replace with a line break.
/// Prefers the last break whose left side fits within `width`; falls back to
/// the last break after `prefix_chars` when a single leading word exceeds
/// `width`.
fn find_wrap_break(
    before: &str,
    prefix_chars: usize,
    width: usize,
    tab_width: usize,
) -> Option<(usize, usize)> {
    let mut col = 0;
    let mut char_idx = 0;
    let mut seen_word = false;
    let mut blank_run: Option<(usize, usize)> = None;
    let mut best_fit: Option<(usize, usize)> = None;
    let mut last_any: Option<(usize, usize)> = None;

    for g in before.graphemes(true) {
        let len = g.chars().count();
        let w = grapheme_width(g, tab_width, col);
        let is_blank = g == " " || g == "\t";
        if char_idx >= prefix_chars {
            if is_blank {
                if seen_word && blank_run.is_none() {
                    blank_run = Some((char_idx, col));
                }
            } else {
                if let Some((ws_start, ws_col)) = blank_run.take() {
                    last_any = Some((ws_start, char_idx));
                    if ws_col <= width {
                        best_fit = Some((ws_start, char_idx));
                    }
                }
                seen_word = true;
            }
        }
        col += w;
        char_idx += len;
    }
    best_fit.or(last_any)
}

/// Split leading spaces and tabs from the rest of `s`.
fn split_leading_blanks(s: &str) -> (&str, &str) {
    let idx = s.find(|c: char| c != ' ' && c != '\t').unwrap_or(s.len());
    s.split_at(idx)
}

/// Match a comment or blockquote prefix at the start of `s`, including at most
/// one following space.
fn match_repeating_prefix(s: &str, markdown: bool) -> Option<&str> {
    if let Some(rest) = s.strip_prefix("///")
        && !rest.starts_with('/')
    {
        return Some(with_optional_space(s, 3));
    }
    if s.starts_with("//!") {
        return Some(with_optional_space(s, 3));
    }
    if let Some(rest) = s.strip_prefix("//")
        && !rest.starts_with('/')
    {
        return Some(with_optional_space(s, 2));
    }
    if !markdown
        && let Some(rest) = s.strip_prefix('#')
        && starts_with_blank_or_end(rest)
    {
        return Some(with_optional_space(s, 1));
    }
    if let Some(rest) = s.strip_prefix("--")
        && starts_with_blank_or_end(rest)
    {
        return Some(with_optional_space(s, 2));
    }
    match_blockquote(s)
}

/// Return `&s[..len + 1]` if byte `len` is `' '`, else `&s[..len]`.
fn with_optional_space(s: &str, len: usize) -> &str {
    if s.as_bytes().get(len) == Some(&b' ') {
        &s[..=len]
    } else {
        &s[..len]
    }
}

/// True if `s` is empty or starts with a space or tab.
fn starts_with_blank_or_end(s: &str) -> bool {
    s.is_empty() || s.starts_with(' ') || s.starts_with('\t')
}

/// Match one or more `>` blockquote markers (with optional spaces between
/// them), followed by space, tab, or end of line.
fn match_blockquote(s: &str) -> Option<&str> {
    if !s.starts_with('>') {
        return None;
    }
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut last_gt = 0;
    while i < bytes.len() {
        if bytes[i] == b'>' {
            i += 1;
            last_gt = i;
        } else if bytes[i] == b' ' {
            let mut j = i;
            while j < bytes.len() && bytes[j] == b' ' {
                j += 1;
            }
            if bytes.get(j) == Some(&b'>') {
                i = j;
            } else {
                break;
            }
        } else {
            break;
        }
    }
    match bytes.get(last_gt) {
        None | Some(b'\t') => Some(&s[..last_gt]),
        Some(b' ') => Some(&s[..=last_gt]),
        Some(_) => None,
    }
}

/// Match an unordered (`- `, `* `, `+ `) or ordered (`1. `, `1) `) list marker.
fn match_list_marker(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    if matches!(bytes.first(), Some(b'-' | b'*' | b'+')) && bytes.get(1) == Some(&b' ') {
        return Some(&s[..2]);
    }
    let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0
        && matches!(bytes.get(digits), Some(b'.' | b')'))
        && bytes.get(digits + 1) == Some(&b' ')
    {
        return Some(&s[..digits + 2]);
    }
    None
}

/// True if `body` opens or closes a Markdown fenced code block.
fn is_fence(body: &str) -> bool {
    body.starts_with("```") || body.starts_with("~~~")
}

/// True if `body` is a Markdown ATX heading (`# `..`###### `).
fn is_markdown_heading(body: &str) -> bool {
    let hashes = body.bytes().take_while(|&b| b == b'#').count();
    (1..=6).contains(&hashes) && starts_with_blank_or_end(&body[hashes..])
}

/// True if `line` is a Markdown thematic break (`---`, `***`, `___`).
fn is_horizontal_rule(line: &str) -> bool {
    let trimmed = line.trim();
    let Some(first) = trimmed.bytes().next() else {
        return false;
    };
    if !matches!(first, b'-' | b'*' | b'_') {
        return false;
    }
    let mut count = 0;
    for b in trimmed.bytes() {
        if b == first {
            count += 1;
        } else if b != b' ' {
            return false;
        }
    }
    count >= 3
}

/// True if `raw` must stay verbatim and break any surrounding paragraph.
fn is_verbatim(raw: &str, parsed: &LinePrefix, markdown: bool) -> bool {
    if parsed.is_empty_body() || is_horizontal_rule(raw) {
        return true;
    }
    markdown
        && parsed.repeating.is_empty()
        && parsed.list_marker.is_empty()
        && is_markdown_heading(&parsed.body)
}

/// Extract line `line` of `text` without its trailing line break.
fn line_str(text: &Rope, line: usize) -> String {
    let start = text.line_to_char(line);
    let end = line_end_char(text, line);
    text.slice(start..end).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(width: usize) -> ReflowConfig {
        ReflowConfig {
            width,
            tab_width: 4,
            markdown: false,
        }
    }

    fn md_cfg(width: usize) -> ReflowConfig {
        ReflowConfig {
            width,
            tab_width: 4,
            markdown: true,
        }
    }

    #[test]
    fn plain_prose_wraps_and_keeps_paragraphs() {
        let input = "one two three\nfour five six\n\nalpha beta gamma";
        assert_eq!(
            reflow_text(input, cfg(12)),
            "one two\nthree four\nfive six\n\nalpha beta\ngamma"
        );
    }

    #[test]
    fn long_word_is_not_broken_mid_word() {
        let input = "see https://example.com/very/long/path here";
        assert_eq!(
            reflow_text(input, cfg(12)),
            "see\nhttps://example.com/very/long/path\nhere"
        );
    }

    #[test]
    fn preserves_leading_indent() {
        let input = "    one two three\n    four five";
        assert_eq!(
            reflow_text(input, cfg(14)),
            "    one two\n    three four\n    five"
        );
    }

    #[test]
    fn comment_prefixes_repeat_and_blank_comment_breaks_paragraph() {
        let slash = "  // alpha beta gamma\n  // delta\n  //\n  // epsilon zeta";
        assert_eq!(
            reflow_text(slash, cfg(16)),
            "  // alpha beta\n  // gamma delta\n  //\n  // epsilon\n  // zeta"
        );
        let doc = "/// one two three four five";
        assert_eq!(
            reflow_text(doc, cfg(14)),
            "/// one two\n/// three four\n/// five"
        );
        let inner = "//! one two three four";
        assert_eq!(
            reflow_text(inner, cfg(12)),
            "//! one two\n//! three\n//! four"
        );
        let hash = "# alpha beta gamma delta";
        assert_eq!(reflow_text(hash, cfg(13)), "# alpha beta\n# gamma delta");
        let dash = "-- alpha beta gamma delta";
        assert_eq!(reflow_text(dash, cfg(14)), "-- alpha beta\n-- gamma delta");
    }

    #[test]
    fn rust_attributes_and_preprocessor_are_not_hash_comments() {
        let attr = parse_prefix("#[derive(Debug)]", false);
        assert_eq!(attr.repeating, "");
        let shebang = parse_prefix("#!/bin/sh", false);
        assert_eq!(shebang.repeating, "");
        let include = parse_prefix("#include <stdio.h>", false);
        assert_eq!(include.repeating, "");
        let hr = parse_prefix("---", false);
        assert_eq!(hr.repeating, "");
    }

    #[test]
    fn blockquotes_and_nested_blockquotes() {
        let input = "> first line of quote\n> second line\n>\n> > nested quote that wraps here";
        assert_eq!(
            reflow_text(input, cfg(18)),
            "> first line of\n> quote second\n> line\n>\n> > nested quote\n> > that wraps\n> > here"
        );
    }

    #[test]
    fn markdown_lists_and_doc_comment_lists() {
        let bullets = "- first item with several\n  wrapped words\n* second item here\n10. ordered item that wraps";
        assert_eq!(
            reflow_text(bullets, md_cfg(18)),
            "- first item with\n  several wrapped\n  words\n* second item here\n10. ordered item\n    that wraps"
        );
        let doc_list = "/// - bullet one that wraps\n///   onto a second line";
        assert_eq!(
            reflow_text(doc_list, cfg(20)),
            "/// - bullet one\n///   that wraps\n///   onto a second\n///   line"
        );
    }

    #[test]
    fn markdown_headings_and_fences_stay_verbatim() {
        let input =
            "# A very long heading that must stay intact\n\n```rust\nlet x = 1 + 2 + 3 + 4;\n```";
        assert_eq!(reflow_text(input, md_cfg(15)), input);
    }

    #[test]
    fn unicode_display_width_and_tabs() {
        // Each CJK char is 2 cells wide: "日本" = 4, "語" = 2, "文字" = 4.
        assert_eq!(reflow_text("日本 語 文字", cfg(8)), "日本 語\n文字");
        // Combining accent "e\u{0301}" has display width 1.
        assert_eq!(
            reflow_text("cafe\u{0301} bar baz", cfg(8)),
            "cafe\u{0301} bar\nbaz"
        );
        // Leading tab with tab_width = 4 takes 4 cells.
        assert_eq!(
            reflow_text("\tone two three", cfg(12)),
            "\tone two\n\tthree"
        );
    }

    #[test]
    fn paragraph_bounds_stops_at_comment_code_boundary() {
        let text = Rope::from_str("// line one\n// line two\nfn main() {}\n");
        assert_eq!(paragraph_bounds(&text, 0, false), Some((0, 1)));
        assert_eq!(paragraph_bounds(&text, 2, false), Some((2, 2)));
    }

    #[test]
    fn auto_wrap_edit_breaks_at_last_fitting_space() {
        let text = Rope::from_str("// hello world foo");
        let edit = auto_wrap_edit(&text, text.len_chars(), cfg(16), true).expect("wrap");
        assert_eq!(edit.start, 14);
        assert_eq!(edit.end, 15);
        assert_eq!(edit.text.as_deref(), Some("\n// "));
    }

    #[test]
    fn auto_wrap_edit_respects_comments_only_and_long_words() {
        let code = Rope::from_str("let x = something_long;");
        assert_eq!(auto_wrap_edit(&code, code.len_chars(), cfg(10), true), None);

        let url_only = Rope::from_str("// https://example.com/long");
        assert_eq!(
            auto_wrap_edit(&url_only, url_only.len_chars(), cfg(12), true),
            None
        );

        let after_url = Rope::from_str("// https://example.com/long next");
        let edit = auto_wrap_edit(&after_url, after_url.len_chars(), cfg(12), true).expect("wrap");
        assert_eq!(edit.start, 27);
        assert_eq!(edit.end, 28);
        assert_eq!(edit.text.as_deref(), Some("\n// "));
    }
}
