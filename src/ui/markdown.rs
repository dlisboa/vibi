//! Lightweight Markdown renderer for hover and signature-help popups.
//!
//! Handles headings (`#`), bold (`**…**`), italic (`*…*`), inline code
//! (`` `…` ``), horizontal rules (`---`, `***`, `___`) and fenced code
//! blocks highlighted with tree-sitter. Code lines keep their indent and
//! do not wrap.

use ropey::Rope;

use super::menu::{Line, Span};
use super::style::Style;
use super::theme::Theme;
use crate::syntax::Syntax;

/// One row of rendered Markdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MdLine {
    /// A row of styled text.
    Text(Line),
    /// A horizontal rule. It has no width of its own: the popup draws it
    /// across its full text width.
    Rule,
}

/// Render `markdown` into rows. Text wraps at `max_width` cells; code
/// blocks do not wrap.
pub fn render_lines(markdown: &str, max_width: usize, theme: &Theme) -> Vec<MdLine> {
    let width = max_width.max(10);
    let mut out = Vec::new();
    let mut lines = markdown.lines().peekable();
    while let Some(raw) = lines.next() {
        let trimmed = raw.trim_start();
        if let Some(fence) = trimmed.strip_prefix("```") {
            let lang = normalize_lang(fence.trim());
            let mut block = Vec::new();
            for next in lines.by_ref() {
                if next.trim_start().starts_with("```") {
                    break;
                }
                block.push(next);
            }
            let code = render_code_block(&block.join("\n"), lang, theme);
            out.extend(code.into_iter().map(MdLine::Text));
        } else if is_rule(raw) {
            out.push(MdLine::Rule);
        } else {
            out.extend(render_text(raw, width, theme).into_iter().map(MdLine::Text));
        }
    }
    out
}

/// Render a line outside a code block: a heading, a blank row or prose.
fn render_text(raw: &str, width: usize, theme: &Theme) -> Vec<Line> {
    let trimmed = raw.trim_start();
    if let Some(heading) = strip_heading(trimmed) {
        let style = theme.get("markup.heading").bold();
        wrap_plain(heading, width)
            .into_iter()
            .map(|part| Line::new(vec![Span::new(part, style)]))
            .collect()
    } else if trimmed.is_empty() {
        vec![Line::default()]
    } else {
        wrap_spans(&parse_inline(raw, theme), width)
    }
}

/// True for a thematic break: at most 3 spaces of indent, then 3 or more
/// of one char of `-`, `*` or `_`, with optional spaces between them.
fn is_rule(raw: &str) -> bool {
    let indent = raw.len() - raw.trim_start_matches(' ').len();
    let mut marks = raw.chars().filter(|c| !c.is_whitespace());
    let Some(first) = marks.next() else {
        return false;
    };
    indent <= 3
        && matches!(first, '-' | '*' | '_')
        && marks.clone().count() >= 2
        && marks.all(|c| c == first)
}

fn strip_heading(s: &str) -> Option<&str> {
    let hashes = s.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && s.as_bytes().get(hashes) == Some(&b' ') {
        Some(s[hashes + 1..].trim())
    } else {
        None
    }
}

/// Map short Markdown fence tags to tree-sitter language ids.
fn normalize_lang(tag: &str) -> Option<&str> {
    let tag = tag.split_whitespace().next().unwrap_or("");
    if tag.is_empty() {
        return None;
    }
    Some(crate::syntax::languages::canonical_name(tag))
}

/// Highlight a fenced code block using tree-sitter if a grammar exists.
fn render_code_block(code: &str, lang: Option<&str>, theme: &Theme) -> Vec<Line> {
    let text = Rope::from_str(code);
    let syntax = lang.and_then(|l| Syntax::parse(&text, l));
    let total = text.len_lines().max(1);
    let spans: Vec<(usize, usize, Style)> = syntax.as_ref().map_or_else(Vec::new, |s| {
        s.highlights(&text, 0..total)
            .into_iter()
            .map(|h| (h.start, h.end, theme.get(h.scope)))
            .collect()
    });
    let mut out = Vec::new();
    for line_idx in 0..total {
        let start = text.line_to_char(line_idx);
        let content: String = text
            .line(line_idx)
            .chars()
            .take_while(|&c| c != '\n')
            .collect();
        out.push(highlighted_line(&content, start, &spans));
    }
    out
}

/// Group consecutive characters of `content` that share the same highlight style.
fn highlighted_line(content: &str, line_start: usize, spans: &[(usize, usize, Style)]) -> Line {
    let mut out: Vec<Span> = Vec::new();
    for (offset, ch) in content.chars().enumerate() {
        let abs = line_start + offset;
        let style = spans
            .iter()
            .rev()
            .find(|&&(s, e, _)| abs >= s && abs < e)
            .map_or(Style::new(), |&(_, _, st)| st);
        if let Some(last) = out.last_mut()
            && last.style == style
        {
            last.text.push(ch);
        } else {
            out.push(Span::new(ch.to_string(), style));
        }
    }
    Line::new(out)
}

/// Parse inline `` `code` ``, `**bold**` and `*italic*` into styled spans.
fn parse_inline(text: &str, theme: &Theme) -> Vec<Span> {
    let mut out = Vec::new();
    let mut rest = text;
    let code_style = theme.get("markup.raw");
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
        {
            out.push(Span::new(&after[..end], code_style));
            rest = &after[end + 1..];
        } else if let Some(after) = rest.strip_prefix("**")
            && let Some(end) = after.find("**")
        {
            out.push(Span::new(&after[..end], Style::new().bold()));
            rest = &after[end + 2..];
        } else if let Some(after) = rest.strip_prefix('*')
            && let Some(end) = after.find('*')
            && end > 0
        {
            out.push(Span::new(&after[..end], Style::new().italic()));
            rest = &after[end + 1..];
        } else {
            let next = rest[1..].find(['`', '*']).map_or(rest.len(), |i| i + 1);
            push_span(&mut out, &rest[..next], Style::new());
            rest = &rest[next..];
        }
    }
    out
}

fn push_span(out: &mut Vec<Span>, text: &str, style: Style) {
    if let Some(last) = out.last_mut()
        && last.style == style
    {
        last.text.push_str(text);
    } else {
        out.push(Span::new(text, style));
    }
}

fn wrap_plain(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let cur_len = cur.chars().count();
        if cur_len > 0 && cur_len + 1 + word.chars().count() > width {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Wrap styled spans into lines of at most `width` chars.
fn wrap_spans(spans: &[Span], width: usize) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut cur: Vec<Span> = Vec::new();
    let mut col = 0usize;
    for span in spans {
        for piece in split_keep_spaces(&span.text) {
            let len = piece.chars().count();
            if col > 0 && col + len > width && !piece.trim().is_empty() {
                lines.push(Line::new(std::mem::take(&mut cur)));
                col = 0;
            }
            if col == 0 && piece.trim().is_empty() {
                continue;
            }
            push_span(&mut cur, piece, span.style);
            col += len;
        }
    }
    if !cur.is_empty() {
        lines.push(Line::new(cur));
    }
    lines
}

fn split_keep_spaces(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut in_space = false;
    for (i, ch) in s.char_indices() {
        let sp = ch.is_whitespace();
        if i > 0 && sp != in_space {
            parts.push(&s[start..i]);
            start = i;
        }
        in_space = sp;
    }
    if start < s.len() {
        parts.push(&s[start..]);
    }
    parts
}
