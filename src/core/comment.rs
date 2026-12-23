//! Line comment toggling (`gcc`) and comment continuation (`<CR>`, `o`, `O`).
//!
//! For `gcc`, each supported language maps to a `CommentStyle`: an opening
//! token (`//`, `#`, `--`) and an optional closing token (`*/`, `-->`).
//! `toggle_lines_edits` removes tokens when every non-blank line is already
//! commented, or inserts them at the longest common leading whitespace.
//!
//! For `<CR>`, `o` and `O`, `on_newline`, `on_open_below` and `on_open_above`
//! continue line and `/* ... */` block comments using the buffer's
//! `CommentSyntax`. The caller skips continuation inside string literals.

use std::ops::Range;

use ropey::Rope;

use crate::core::changeset::Edit;
use crate::core::chars::is_blank;
use crate::core::position::{
    indent_end, indent_text, line_bounds, line_end_char, line_text, split_indent,
};

/// Maximum lines to scan upward when searching for an unclosed `/*`.
const MAX_BLOCK_SCAN: usize = 500;

/// The tokens that comment one line in a language (`gcc`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommentStyle {
    /// The token inserted before the line content, for example `"//"` or `"<!--"`.
    pub open: &'static str,
    /// Longer line-comment tokens recognized when uncommenting, such as
    /// Rust's `"//!"` and `"///"`.
    pub extra_open: &'static [&'static str],
    /// The token appended after the line content, if the language uses
    /// paired delimiters such as `/* ... */` or `<!-- ... -->`.
    pub close: Option<&'static str>,
}

/// Comment delimiters for a language, used for comment continuation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CommentSyntax {
    /// Line comment prefixes, longest first (for example `///`, `//!`, `//`).
    pub line: &'static [&'static str],
    /// True if the language uses `/* ... */` block comments.
    pub c_block: bool,
}

/// Action for `<CR>` on a comment line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommentAction {
    /// Insert `\n{prefix}` before the cursor and optional `tail` after it.
    Continue {
        /// Indentation and comment prefix placed before the cursor.
        prefix: String,
        /// Optional text inserted after the cursor (for example `\n */` when
        /// splitting `/*|*/`).
        tail: Option<String>,
    },
    /// Replace an empty continued comment line (`start..end`) with `replacement`.
    StripEmpty {
        /// First char of the line.
        start: usize,
        /// End char of the line (before `\n`).
        end: usize,
        /// Replacement text (base indentation without the comment marker).
        replacement: String,
    },
}

/// The parts of the cursor line that `<CR>` looks at.
struct LineCtx<'a> {
    line: usize,
    bounds: Range<usize>,
    indent: &'a str,
    /// The line after the indent.
    rest: &'a str,
    /// The line before the cursor, with the indent.
    before: &'a str,
    /// The line after the cursor.
    after: &'a str,
}

impl LineCtx<'_> {
    /// True if the cursor is after `marker`, which is the start of `rest`.
    fn is_after(&self, marker: &str) -> bool {
        self.before.len() >= self.indent.len() + marker.len()
    }

    /// True if a `*/` is between the indent and the cursor.
    fn is_after_close(&self) -> bool {
        has_closing_star_slash(&self.before[self.indent.len()..])
    }
}

/// The line comment style for an LSP language id, or `None` if the
/// language has no comment syntax.
pub fn style_for(language: &str) -> Option<CommentStyle> {
    let line = |open, extra_open| CommentStyle {
        open,
        extra_open,
        close: None,
    };
    let wrap = |open, close| CommentStyle {
        open,
        extra_open: &[],
        close: Some(close),
    };
    Some(match language {
        "rust" | "c" | "cpp" => line("//", &["//!", "///"]),
        "typescript" | "typescriptreact" | "javascript" | "javascriptreact" => line("//", &["///"]),
        "go" => line("//", &[]),
        "python" | "ruby" | "shellscript" | "fish" | "toml" | "yaml" | "dockerfile" => {
            line("#", &[])
        }
        "lua" => line("--", &["---"]),
        "sql" => line("--", &[]),
        "css" => wrap("/*", "*/"),
        "html" | "markdown" => wrap("<!--", "-->"),
        _ => return None,
    })
}

/// The edits that toggle `style` comments on `lines` (sorted, unique
/// 0-based line indices). Blank lines stay untouched.
pub fn toggle_lines_edits(text: &Rope, lines: &[usize], style: CommentStyle) -> Vec<Edit> {
    let non_blank: Vec<usize> = lines
        .iter()
        .copied()
        .filter(|&line| indent_end(text, line) < line_end_char(text, line))
        .collect();
    if non_blank.is_empty() {
        return Vec::new();
    }
    let uncomment = non_blank
        .iter()
        .all(|&line| is_commented(text, line, style));
    let mut edits = Vec::new();
    if uncomment {
        for &line in &non_blank {
            uncomment_line(text, line, style, &mut edits);
        }
    } else {
        let indent = common_indent(text, &non_blank);
        for &line in &non_blank {
            comment_line(text, line, indent, style, &mut edits);
        }
    }
    edits
}

/// Compute the comment action for `<CR>` at `pos`, or `None` for normal indent.
pub fn on_newline(text: &Rope, pos: usize, syntax: CommentSyntax) -> Option<CommentAction> {
    if syntax.line.is_empty() && !syntax.c_block {
        return None;
    }
    let line = text.char_to_line(pos.min(text.len_chars()));
    let bounds = line_bounds(text, line);
    let line_str = line_text(text, line);
    let (indent, rest) = split_indent(&line_str);
    let col = pos.saturating_sub(bounds.start);
    let (before, after) = line_str.split_at(char_to_byte_offset(&line_str, col));
    let ctx = LineCtx {
        line,
        bounds,
        indent,
        rest,
        before,
        after,
    };
    if let Some(marker) = matching_line_marker(rest, syntax.line) {
        return ctx
            .is_after(marker)
            .then(|| continue_marker(&ctx, marker, indent));
    }
    if syntax.c_block {
        block_comment_newline(text, &ctx)
    } else {
        None
    }
}

/// Compute the inserted prefix (indent + comment leader) for `o` below `line`.
pub fn on_open_below(text: &Rope, line: usize, syntax: CommentSyntax) -> Option<String> {
    let line_str = line_text(text, line);
    let (indent, rest) = split_indent(&line_str);
    if let Some(marker) = matching_line_marker(rest, syntax.line) {
        return Some(marker_prefix(indent, marker, rest));
    }
    if !syntax.c_block {
        return None;
    }
    if rest.starts_with("/*") {
        return (!has_closing_star_slash(rest)).then(|| format!("{indent} * "));
    }
    if rest.starts_with('*') && in_block_comment(text, line) {
        return Some(if has_closing_star_slash(rest) {
            block_base_indent(indent)
        } else {
            marker_prefix(indent, "*", rest)
        });
    }
    None
}

/// Compute the inserted prefix (indent + comment leader) for `O` above `line`.
pub fn on_open_above(text: &Rope, line: usize, syntax: CommentSyntax) -> Option<String> {
    let line_str = line_text(text, line);
    let (indent, rest) = split_indent(&line_str);
    if let Some(marker) = matching_line_marker(rest, syntax.line) {
        return Some(marker_prefix(indent, marker, rest));
    }
    let in_block = syntax.c_block && rest.starts_with('*') && in_block_comment(text, line);
    in_block.then(|| format!("{indent}* "))
}

/// True if `line` sits inside an unclosed `/*` block comment opened on an earlier line.
pub fn in_block_comment(text: &Rope, line: usize) -> bool {
    block_comment_opener(text, line).is_some()
}

/// Line index of the unclosed `/*` that opens a block comment enclosing `line`.
pub fn block_comment_opener(text: &Rope, line: usize) -> Option<usize> {
    let floor = line.saturating_sub(MAX_BLOCK_SCAN);
    for l in (floor..line).rev() {
        match scan_block_events(&line_text(text, l)) {
            Some(true) => return Some(l),
            Some(false) => return None,
            None => {}
        }
    }
    None
}

/// True if `s` (starting at `/*` or inside a block comment) contains a closing `*/`.
pub fn has_closing_star_slash(s: &str) -> bool {
    let search = s.strip_prefix("/*").unwrap_or(s);
    search.contains("*/")
}

/// Remove the single alignment space that ` *` and ` */` add under `/*`.
pub fn block_base_indent(indent: &str) -> String {
    indent.strip_suffix(' ').unwrap_or(indent).to_string()
}

/// The opening token that starts `trimmed`, preferring longer doc-comment
/// tokens in `style.extra_open`.
fn matched_open(trimmed: &str, style: CommentStyle) -> Option<&'static str> {
    for &token in style.extra_open {
        if let Some(rest) = trimmed.strip_prefix(token)
            && !is_continued_run(token, rest)
        {
            return Some(token);
        }
    }
    trimmed.starts_with(style.open).then_some(style.open)
}

/// True if `token` repeats one char (such as `///` or `---`) and `rest`
/// starts with that same char, so `////` stays a regular `//` comment.
fn is_continued_run(token: &str, rest: &str) -> bool {
    let Some(first) = token.chars().next() else {
        return false;
    };
    token.chars().all(|c| c == first) && rest.starts_with(first)
}

/// True if `line` already carries the tokens of `style`.
fn is_commented(text: &Rope, line: usize, style: CommentStyle) -> bool {
    let content = line_text(text, line);
    let trimmed = content.trim_matches(is_blank);
    let Some(open) = matched_open(trimmed, style) else {
        return false;
    };
    match style.close {
        Some(close) => trimmed
            .strip_prefix(open)
            .and_then(|rest| rest.strip_suffix(close))
            .is_some(),
        None => true,
    }
}

/// The char count of the longest common leading `' '`/`'\t'` prefix across
/// `lines`.
fn common_indent(text: &Rope, lines: &[usize]) -> usize {
    let indents: Vec<String> = lines.iter().map(|&line| indent_text(text, line)).collect();
    // A prefix that all the indents share is a prefix of the first indent.
    let shared_with_first = |indent: &String| {
        let pairs = indents[0].chars().zip(indent.chars());
        pairs.take_while(|(a, b)| a == b).count()
    };
    indents.iter().map(shared_with_first).min().unwrap_or(0)
}

/// Append edits that comment `line` at char offset `indent`.
fn comment_line(
    text: &Rope,
    line: usize,
    indent: usize,
    style: CommentStyle,
    edits: &mut Vec<Edit>,
) {
    let at = text.line_to_char(line) + indent;
    edits.push(Edit {
        start: at,
        end: at,
        text: Some(format!("{} ", style.open)),
    });
    if let Some(close) = style.close {
        let end = line_end_char(text, line);
        edits.push(Edit {
            start: end,
            end,
            text: Some(format!(" {close}")),
        });
    }
}

/// Append edits that remove the comment tokens from `line`, each with one
/// space on its inner side.
fn uncomment_line(text: &Rope, line: usize, style: CommentStyle, edits: &mut Vec<Edit>) {
    let content = line_text(text, line);
    let trimmed = content.trim_matches(is_blank);
    let open = matched_open(trimmed, style).unwrap_or(style.open);
    let start = indent_end(text, line);
    let mut open_end = start + open.chars().count();

    // The text of the comment ends at the close token, or at the line end.
    let comment_end = start + trimmed.chars().count();
    let mut text_end = match style.close {
        Some(close) => comment_end - close.chars().count(),
        None => line_end_char(text, line),
    };
    if open_end < text_end && text.char(open_end) == ' ' {
        open_end += 1;
    }
    edits.push(delete(start, open_end));
    if style.close.is_some() {
        if open_end < text_end && text.char(text_end - 1) == ' ' {
            text_end -= 1;
        }
        edits.push(delete(text_end, comment_end));
    }
}

fn delete(start: usize, end: usize) -> Edit {
    Edit {
        start,
        end,
        text: None,
    }
}

/// `<CR>` after `marker` on a comment line. Continue the comment on the new
/// line. If the line has a marker but no text, end the comment: the indent
/// `base` replaces the marker.
fn continue_marker(ctx: &LineCtx<'_>, marker: &str, base: &str) -> CommentAction {
    if ctx.rest[marker.len()..].trim().is_empty() {
        return CommentAction::StripEmpty {
            start: ctx.bounds.start,
            end: ctx.bounds.end,
            replacement: base.to_string(),
        };
    }
    CommentAction::Continue {
        prefix: marker_prefix(ctx.indent, marker, ctx.rest),
        tail: None,
    }
}

/// Handle `<CR>` inside or on a `/* ... */` block comment line.
fn block_comment_newline(text: &Rope, ctx: &LineCtx<'_>) -> Option<CommentAction> {
    let indent = ctx.indent;
    if ctx.rest.starts_with("/*") {
        if !ctx.is_after("/*") || ctx.is_after_close() {
            return None;
        }
        let splits_empty = ctx.after.starts_with("*/");
        return Some(CommentAction::Continue {
            prefix: format!("{indent} * "),
            tail: splits_empty.then(|| format!("\n{indent} ")),
        });
    }
    // A `*/` is one token: there is no comment to continue between its chars.
    let marker = if ctx.rest.starts_with("*/") {
        "*/"
    } else {
        "*"
    };
    if !ctx.rest.starts_with(marker) || !ctx.is_after(marker) || !in_block_comment(text, ctx.line) {
        return None;
    }
    let base = block_base_indent(indent);
    if ctx.is_after_close() {
        return Some(CommentAction::Continue {
            prefix: base,
            tail: None,
        });
    }
    Some(continue_marker(ctx, marker, &base))
}

/// First marker in `markers` that `rest` starts with.
fn matching_line_marker<'a>(rest: &str, markers: &'a [&'a str]) -> Option<&'a str> {
    markers.iter().copied().find(|m| rest.starts_with(m))
}

/// The indent and the `marker` for a new comment line, with a space if the
/// text after the marker in `rest` starts with a blank, or if there is none.
fn marker_prefix(indent: &str, marker: &str, rest: &str) -> String {
    let body = &rest[marker.len()..];
    let gap = if body.is_empty() || body.starts_with(is_blank) {
        " "
    } else {
        ""
    };
    format!("{indent}{marker}{gap}")
}

/// Scan a single line for `/*` and `*/`, returning the last state seen:
/// `Some(true)` if an unclosed `/*` remains, `Some(false)` if closed, or `None`.
fn scan_block_events(line: &str) -> Option<bool> {
    let bytes = line.as_bytes();
    let star_line = line.trim_start().starts_with('*');
    let mut last = None;
    let mut i = 0;
    while i < bytes.len() {
        let next = bytes.get(i + 1).copied();
        if bytes[i] == b'/' && next == Some(b'*') {
            last = Some(true);
            i += 2;
        } else if bytes[i] == b'*' && next == Some(b'/') {
            last = Some(false);
            i += 2;
        } else if last != Some(true) && bytes[i] == b'/' && next == Some(b'/') {
            break;
        } else if !star_line && last != Some(true) && bytes[i] == b'"' {
            i = skip_quoted(bytes, i + 1);
        } else {
            i += 1;
        }
    }
    last
}

/// Advance past a double-quoted literal starting at `i` (after the opening `"`).
fn skip_quoted(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i] == b'"' {
            return i + 1;
        } else {
            i += 1;
        }
    }
    bytes.len()
}

/// Byte offset of char index `col` within `s`.
fn char_to_byte_offset(s: &str, col: usize) -> usize {
    s.char_indices().nth(col).map_or(s.len(), |(byte, _)| byte)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::changeset::ChangeSet;

    const RUST: CommentSyntax = CommentSyntax {
        line: &["///", "//!", "//"],
        c_block: true,
    };
    const PYTHON: CommentSyntax = CommentSyntax {
        line: &["#"],
        c_block: false,
    };
    const LUA: CommentSyntax = CommentSyntax {
        line: &["---", "--"],
        c_block: false,
    };

    fn toggle(input: &str, lines: &[usize], lang: &str) -> String {
        let mut rope = Rope::from_str(input);
        let style = style_for(lang).expect("supported language");
        let edits = toggle_lines_edits(&rope, lines, style);
        let cs = ChangeSet::from_edits(rope.len_chars(), edits);
        cs.apply(&mut rope);
        rope.to_string()
    }

    #[test]
    fn style_table_covers_languages_and_rejects_json() {
        assert_eq!(
            style_for("rust"),
            Some(CommentStyle {
                open: "//",
                extra_open: &["//!", "///"],
                close: None
            })
        );
        assert_eq!(
            style_for("python"),
            Some(CommentStyle {
                open: "#",
                extra_open: &[],
                close: None
            })
        );
        assert_eq!(
            style_for("lua"),
            Some(CommentStyle {
                open: "--",
                extra_open: &["---"],
                close: None
            })
        );
        assert_eq!(
            style_for("css"),
            Some(CommentStyle {
                open: "/*",
                extra_open: &[],
                close: Some("*/")
            })
        );
        assert_eq!(
            style_for("html"),
            Some(CommentStyle {
                open: "<!--",
                extra_open: &[],
                close: Some("-->")
            })
        );
        assert_eq!(style_for("json"), None);
        assert_eq!(style_for("unknown"), None);
    }

    #[test]
    fn block_comment_handles_short_and_degenerate_delimiters() {
        assert_eq!(toggle("/*/\n", &[0], "css"), "/* /*/ */\n");
        assert_eq!(toggle("/**/\n", &[0], "css"), "\n");
        assert_eq!(toggle("/* */\n", &[0], "css"), "\n");
        assert_eq!(toggle("<!-- -->\n", &[0], "html"), "\n");
        assert_eq!(toggle("<!---->\n", &[0], "html"), "\n");
    }

    #[test]
    fn mixed_tabs_and_spaces_use_common_prefix() {
        let out = toggle("\ta\n    b\n", &[0, 1], "rust");
        assert_eq!(out, "// \ta\n//     b\n");
        assert_eq!(toggle(&out, &[0, 1], "rust"), "\ta\n    b\n");
    }

    #[test]
    fn comment_only_line_uncomments_to_empty() {
        assert_eq!(toggle("//\n", &[0], "rust"), "\n");
        assert_eq!(toggle("  // \n", &[0], "rust"), "  \n");
    }

    #[test]
    fn line_comment_continue_and_strip() {
        let rope = Rope::from_str("  // hello");
        assert_eq!(
            on_newline(&rope, 10, RUST),
            Some(CommentAction::Continue {
                prefix: "  // ".into(),
                tail: None,
            })
        );
        // Cursor before `//` does not duplicate marker
        assert_eq!(on_newline(&rope, 2, RUST), None);
        // Empty continued comment strips on `<CR>`
        let empty = Rope::from_str("  // ");
        assert_eq!(
            on_newline(&empty, 5, RUST),
            Some(CommentAction::StripEmpty {
                start: 0,
                end: 5,
                replacement: "  ".into(),
            })
        );
    }

    #[test]
    fn doc_hash_and_lua_prefixes() {
        assert_eq!(
            on_open_below(&Rope::from_str("  /// doc"), 0, RUST),
            Some("  /// ".into())
        );
        assert_eq!(
            on_open_below(&Rope::from_str("//! mod"), 0, RUST),
            Some("//! ".into())
        );
        assert_eq!(
            on_open_below(&Rope::from_str("    # py"), 0, PYTHON),
            Some("    # ".into())
        );
        assert_eq!(
            on_open_above(&Rope::from_str("  -- lua"), 0, LUA),
            Some("  -- ".into())
        );
    }

    #[test]
    fn block_comment_states() {
        let block = Rope::from_str("  /*\n   * body\n   */");
        assert_eq!(on_open_below(&block, 0, RUST), Some("   * ".into()));
        assert_eq!(on_open_above(&block, 0, RUST), None);
        assert_eq!(on_open_below(&block, 1, RUST), Some("   * ".into()));
        assert_eq!(on_open_above(&block, 1, RUST), Some("   * ".into()));
        assert_eq!(on_open_above(&block, 2, RUST), Some("   * ".into()));
        assert_eq!(on_open_below(&block, 2, RUST), Some("  ".into()));

        // Splitting `/*|*/`
        let pair = Rope::from_str("  /**/");
        assert_eq!(
            on_newline(&pair, 4, RUST),
            Some(CommentAction::Continue {
                prefix: "   * ".into(),
                tail: Some("\n   ".into()),
            })
        );

        // `/*/` is not closed
        assert!(!has_closing_star_slash("/*/"));
        assert!(has_closing_star_slash("/**/"));

        // String containing `/*` does not open a block comment
        let fake = Rope::from_str("let s = \"/*\";\n*ptr = 1;");
        assert!(!in_block_comment(&fake, 1));
    }
}
