//! Line comment styles and toggle edits for `gcc`.
//!
//! Each supported language maps to a `CommentStyle`: an opening token
//! (`//`, `#`, `--`) and an optional closing token (`*/`, `-->`).
//!
//! `toggle_lines_edits` inspects all non-blank target lines:
//!
//! - If every non-blank line already starts (and, for wrapped styles,
//!   ends) with the comment tokens, remove the tokens from each non-blank
//!   line.
//! - Otherwise, insert the tokens on each non-blank line at the longest
//!   common leading whitespace prefix of those lines.
//! - Blank lines stay untouched.

use ropey::Rope;

use crate::core::changeset::Edit;
use crate::core::position::{line_end_char, line_len_no_eol};

/// The tokens that comment one line in a language.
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
        .filter(|&line| !is_blank(text, line))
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

/// The text of `line` without its trailing line break.
fn line_content(text: &Rope, line: usize) -> String {
    let start = text.line_to_char(line);
    let end = line_end_char(text, line);
    text.slice(start..end).to_string()
}

/// True if `line` has only spaces, tabs, or no chars.
fn is_blank(text: &Rope, line: usize) -> bool {
    let start = text.line_to_char(line);
    let end = line_end_char(text, line);
    text.slice(start..end)
        .chars()
        .all(|c| c == ' ' || c == '\t')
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
    let content = line_content(text, line);
    let trimmed = content.trim_matches([' ', '\t']);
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
    let mut prefix: Option<Vec<char>> = None;
    for &line in lines {
        let blanks: Vec<char> = text
            .line(line)
            .chars()
            .take(line_len_no_eol(text, line))
            .take_while(|&c| c == ' ' || c == '\t')
            .collect();
        prefix = Some(match prefix {
            None => blanks,
            Some(prev) => prev
                .into_iter()
                .zip(blanks)
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a)
                .collect(),
        });
    }
    prefix.map_or(0, |p| p.len())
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

/// Append edits that remove the comment tokens from `line`.
fn uncomment_line(text: &Rope, line: usize, style: CommentStyle, edits: &mut Vec<Edit>) {
    let start = text.line_to_char(line);
    let end = line_end_char(text, line);
    let content = line_content(text, line);
    let lead = content
        .chars()
        .take_while(|&c| c == ' ' || c == '\t')
        .count();
    let trimmed = content.trim_matches([' ', '\t']);
    let open = matched_open(trimmed, style).unwrap_or(style.open);
    let open_start = start + lead;
    let mut open_end = open_start + open.chars().count();
    if let Some(close) = style.close {
        uncomment_wrapped(text, &content, end, open_start, open_end, close, edits);
        return;
    }
    if open_end < end && text.char(open_end) == ' ' {
        open_end += 1;
    }
    edits.push(delete(open_start, open_end));
}

/// Append edits that remove paired comment delimiters (`/* ... */`, `<!-- ... -->`).
fn uncomment_wrapped(
    text: &Rope,
    content: &str,
    end: usize,
    open_start: usize,
    mut open_end: usize,
    close: &str,
    edits: &mut Vec<Edit>,
) {
    let trail = content
        .chars()
        .rev()
        .take_while(|&c| c == ' ' || c == '\t')
        .count();
    let trail_end = end - trail;
    let mut close_start = trail_end - close.chars().count();
    if open_end < close_start && text.char(open_end) == ' ' {
        open_end += 1;
    }
    if close_start > open_end && text.char(close_start - 1) == ' ' {
        close_start -= 1;
    }
    edits.push(delete(open_start, open_end));
    edits.push(delete(close_start, trail_end));
}

fn delete(start: usize, end: usize) -> Edit {
    Edit {
        start,
        end,
        text: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::changeset::ChangeSet;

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
}
