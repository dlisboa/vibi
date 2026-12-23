//! Indentation detection, block auto-indent and indent operators (`>`, `<`, `=`).
//!
//! The indent unit is `tab_width` spaces (with `expand_tab`) or one tab.
//! `<` removes up to one unit: a tab, or up to `tab_width` spaces. `=`
//! reindents lines using bracket matching, block-opening rules and block
//! comment alignment. Empty lines never get an indent.

use std::collections::BTreeMap;

use ropey::Rope;

use crate::core::changeset::Edit;
use crate::core::comment::{
    self, CommentSyntax, block_base_indent, block_comment_opener, has_closing_star_slash,
};
use crate::core::position::{line_end_char, line_len_no_eol};

/// Maximum lines inspected when detecting a file's indentation style.
const MAX_DETECT_LINES: usize = 1000;

/// Maximum lines scanned upward when matching an opening bracket.
const MAX_MATCH_SCAN: usize = 500;

/// Candidate space-indent widths for auto-detection.
const DETECT_WIDTHS: [usize; 4] = [2, 4, 8, 3];

/// The three indent changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndentOp {
    /// `>`
    Indent,
    /// `<`
    Dedent,
    /// `=`
    Reindent,
}

/// What a syntax tree says about the indent of one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    /// Do not change the line: it is in a string.
    Keep,
    /// Move the line as line `from` moves: it is in a comment or in raw
    /// text that starts there.
    Shift {
        /// The first line of the comment or the raw text.
        from: usize,
    },
    /// The indent of line `anchor`, or column 0, and `levels` more units.
    Level {
        /// The line that the indent counts from.
        anchor: Option<usize>,
        /// The levels to add.
        levels: usize,
    },
}

/// Indentation style detected from a document's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectedIndent {
    /// Indented with tabs (`expand_tab = false`; keep global `tab_width`).
    Tabs,
    /// Indented with `width` spaces per level (`expand_tab = true`).
    Spaces(usize),
}

/// Keyword-delimited block style for languages without braces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeywordBlocks {
    /// Brace-delimited or indentation-delimited language.
    #[default]
    None,
    /// Ruby (`def`/`class`/`if`/`do` ... `end`).
    Ruby,
    /// Lua (`function`/`then`/`do`/`repeat` ... `end`/`until`).
    Lua,
    /// POSIX shell (`then`/`do` ... `fi`/`done`).
    Shell,
    /// Fish (`function`/`if`/`for`/`while`/`switch`/`begin` ... `end`).
    Fish,
}

/// Language-specific rules for auto-indent and `=` reindent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IndentRules {
    /// Comment syntax, used to ignore trailing comments and align `/* */`.
    pub comments: CommentSyntax,
    /// A trailing `:` opens a block (Python, YAML).
    pub colon_opens: bool,
    /// `case ...:` and `default:` open a block (C, JS, TS, Go).
    pub switch_case: bool,
    /// Single quotes delimit strings (false for Rust/C/Go lifetimes and char literals).
    pub single_quote_strings: bool,
    /// Keyword-delimited blocks.
    pub keyword_blocks: KeywordBlocks,
}

/// How one line indents. Each line can be in another language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineIndent {
    /// The rules of the line's language.
    pub rules: IndentRules,
    /// The text of one indent level.
    pub unit: String,
    /// The width of one level, which a dedent removes.
    pub tab: usize,
}

/// The text of one indent level.
pub fn indent_unit(expand_tab: bool, tab_width: usize) -> String {
    if expand_tab {
        " ".repeat(tab_width.max(1))
    } else {
        "\t".to_string()
    }
}

/// The leading blanks of `line`.
pub fn leading_blanks(text: &Rope, line: usize) -> String {
    text.line(line)
        .chars()
        .take_while(|&c| c == ' ' || c == '\t')
        .collect()
}

/// The indent of the first non-blank line above `line`, or empty.
pub fn previous_indent(text: &Rope, line: usize) -> String {
    (0..line)
        .rev()
        .find(|&l| line_len_no_eol(text, l) > 0)
        .map_or_else(String::new, |l| leading_blanks(text, l))
}

/// Detect whether `text` uses tabs or spaces (and how many spaces per level).
/// Return `None` when the text has no clear indentation signal.
pub fn detect_indent(text: &Rope) -> Option<DetectedIndent> {
    let mut tab_lines = 0usize;
    let mut space_lines = 0usize;
    let mut votes = [0usize; 4];
    let mut prev_spaces = 0usize;
    let limit = text.len_lines().min(MAX_DETECT_LINES);

    for line in 0..limit {
        let s = line_str(text, line);
        let trimmed = s.trim_start_matches([' ', '\t']);
        if trimmed.is_empty() {
            continue;
        }
        let blanks = &s[..s.len() - trimmed.len()];
        if blanks.starts_with('\t') {
            tab_lines += 1;
        } else if !blanks.contains('\t') && !trimmed.starts_with('*') {
            let count = blanks.len();
            if count > 0 {
                space_lines += 1;
            }
            record_space_delta(&mut votes, prev_spaces, count);
            prev_spaces = count;
        }
    }
    choose_detected(tab_lines, space_lines, votes)
}

/// Vote on the space width difference between consecutive non-blank lines.
fn record_space_delta(votes: &mut [usize; 4], prev: usize, cur: usize) {
    let diff = prev.abs_diff(cur);
    let weight = if cur > prev { 2 } else { 1 };
    if let Some(i) = DETECT_WIDTHS.iter().position(|&w| w == diff) {
        votes[i] += weight;
    }
}

/// Pick tabs or the winning space width from the tallied counts.
fn choose_detected(
    tab_lines: usize,
    space_lines: usize,
    votes: [usize; 4],
) -> Option<DetectedIndent> {
    if tab_lines == 0 && space_lines == 0 {
        return None;
    }
    if tab_lines > space_lines {
        return Some(DetectedIndent::Tabs);
    }
    let best = votes
        .iter()
        .enumerate()
        .filter(|(_, v)| **v > 0)
        .max_by_key(|&(i, &v)| (v, std::cmp::Reverse(i)))
        .map(|(i, _)| DETECT_WIDTHS[i])?;
    Some(DetectedIndent::Spaces(best))
}

/// Compute `(prefix, tail)` for `<CR>` at `pos` on a code line.
/// When the cursor sits between matching brackets (`{|}`, `(|)`, `[|]`),
/// `tail` places the closing bracket on its own line at the outer indent.
pub fn newline_indent(
    text: &Rope,
    pos: usize,
    unit: &str,
    rules: IndentRules,
) -> (String, Option<String>) {
    let pos = pos.min(text.len_chars());
    let line = text.char_to_line(pos);
    let line_start = text.line_to_char(line);
    let line_end = line_end_char(text, line);
    let indent: String = text
        .slice(line_start..pos)
        .chars()
        .take_while(|&c| c == ' ' || c == '\t')
        .collect();
    let before = text.slice(line_start..pos).to_string();
    let after = text.slice(pos..line_end).to_string();

    if between_matching_brackets(&before, &after) {
        return (format!("{indent}{unit}"), Some(format!("\n{indent}")));
    }
    if opens_block(&before, rules) {
        return (format!("{indent}{unit}"), None);
    }
    (indent, None)
}

/// Compute the initial indent for `o` below `line` on a code line.
pub fn open_below_indent(text: &Rope, line: usize, unit: &str, rules: IndentRules) -> String {
    let indent = leading_blanks(text, line);
    if opens_block(&line_str(text, line), rules) {
        format!("{indent}{unit}")
    } else {
        indent
    }
}

/// Compute the initial indent for `O` above `line` on a code line.
pub fn open_above_indent(text: &Rope, line: usize, unit: &str, rules: IndentRules) -> String {
    let cur_indent = leading_blanks(text, line);
    if line > 0 && !is_blank(text, line - 1) && opens_block(&line_str(text, line - 1), rules) {
        return format!("{}{unit}", leading_blanks(text, line - 1));
    }
    let cur = line_str(text, line);
    let trimmed = cur.trim_start();
    if trimmed.starts_with(['}', ')', ']']) {
        return format!("{cur_indent}{unit}");
    }
    cur_indent
}

/// When typing a closing bracket `ch` on a whitespace-only line, return an
/// edit that aligns the line with its matching opener and inserts `ch`.
pub fn closing_dedent(text: &Rope, pos: usize, ch: char, rules: IndentRules) -> Option<Edit> {
    if !matches!(ch, '}' | ')' | ']') {
        return None;
    }
    let line = text.char_to_line(pos.min(text.len_chars()));
    let line_start = text.line_to_char(line);
    let line_end = line_end_char(text, line);
    let before = text.slice(line_start..pos).to_string();
    let after = text.slice(pos..line_end).to_string();
    if before.is_empty()
        || !before.chars().all(|c| c == ' ' || c == '\t')
        || !after.trim().is_empty()
    {
        return None;
    }
    let open_line = matching_opener_line(text, line, &[ch], rules)?;
    let target = leading_blanks(text, open_line);
    (target.chars().count() < before.chars().count()).then(|| Edit {
        start: line_start,
        end: pos,
        text: Some(format!("{target}{ch}")),
    })
}

/// Compute reindent edits (`=`) for `lines` (sorted, deduplicated). A line
/// with a `hint` follows it. The other lines use bracket matching, block
/// rules and block comment alignment. `style` gives the rules and the
/// indent unit of each line.
pub fn reindent_edits(
    text: &Rope,
    lines: &[usize],
    style: impl Fn(usize) -> LineIndent,
    hint: &dyn Fn(usize) -> Option<Hint>,
) -> Vec<Edit> {
    let mut computed: BTreeMap<usize, String> = BTreeMap::new();
    let mut edits = Vec::new();
    for &line in lines {
        if is_blank(text, line) {
            continue;
        }
        let own = style(line);
        let target = match hint(line) {
            Some(hint) => hinted_indent(text, line, hint, &own.unit, &computed),
            None => target_indent_for(text, line, &own, &style, &computed),
        };
        let reindent = IndentOp::Reindent;
        if let Some(edit) = indent_edit(text, line, reindent, &own.unit, own.tab, &target) {
            edits.push(edit);
        }
        computed.insert(line, target);
    }
    edits
}

/// The indent that `hint` gives `line`. `computed` has the new indent of
/// the earlier lines.
pub fn hinted_indent(
    text: &Rope,
    line: usize,
    hint: Hint,
    unit: &str,
    computed: &BTreeMap<usize, String>,
) -> String {
    match hint {
        Hint::Keep => leading_blanks(text, line),
        Hint::Level { anchor, levels } => {
            let base = anchor.map_or_else(String::new, |a| indent_of(text, a, computed));
            base + &unit.repeat(levels)
        }
        Hint::Shift { from } => {
            let now = leading_blanks(text, line);
            let was = leading_blanks(text, from);
            let is = indent_of(text, from, computed);
            // A line that is left of line `from` has no suffix to keep.
            now.strip_prefix(&was)
                .map_or_else(|| is.clone(), |rest| format!("{is}{rest}"))
        }
    }
}

/// The edit that changes the indent of `line` for `op`, if any.
/// `target` is the indent for `=`.
pub fn indent_edit(
    text: &Rope,
    line: usize,
    op: IndentOp,
    unit: &str,
    tab: usize,
    target: &str,
) -> Option<Edit> {
    if line_len_no_eol(text, line) == 0 {
        return None;
    }
    let start = text.line_to_char(line);
    let current = leading_blanks(text, line);
    match op {
        IndentOp::Indent => Some(Edit {
            start,
            end: start,
            text: Some(unit.to_string()),
        }),
        IndentOp::Dedent => {
            let remove = dedent_width(&current, tab);
            (remove > 0).then_some(Edit {
                start,
                end: start + remove,
                text: None,
            })
        }
        IndentOp::Reindent => (current != target).then(|| Edit {
            start,
            end: start + current.chars().count(),
            text: Some(target.to_string()),
        }),
    }
}

/// Compute the target indent for `line` during `=` reindent.
fn target_indent_for(
    text: &Rope,
    line: usize,
    own: &LineIndent,
    style: &impl Fn(usize) -> LineIndent,
    computed: &BTreeMap<usize, String>,
) -> String {
    let rules = own.rules;
    let cur = line_str(text, line);
    let trimmed = cur.trim_start();
    if rules.comments.c_block
        && trimmed.starts_with('*')
        && let Some(open_line) = block_comment_opener(text, line)
    {
        return format!("{} ", indent_of(text, open_line, computed));
    }
    let closers: Vec<char> = trimmed
        .chars()
        .take_while(|c| matches!(c, '}' | ')' | ']'))
        .collect();
    if !closers.is_empty()
        && let Some(open_line) = matching_opener_line(text, line, &closers, rules)
    {
        return indent_of(text, open_line, computed);
    }
    let Some(prev) = prev_non_blank(text, line) else {
        return String::new();
    };
    // The line above opens a block by the rules of its own language.
    let expected = expected_after_prev(text, prev, &own.unit, style(prev).rules, computed);
    if !closers.is_empty() || dedents_line(trimmed, rules) {
        dedent_once(&expected, own.tab)
    } else {
        expected
    }
}

/// The indent expected on a line following `prev`.
fn expected_after_prev(
    text: &Rope,
    prev: usize,
    unit: &str,
    rules: IndentRules,
    computed: &BTreeMap<usize, String>,
) -> String {
    let mut base = indent_of(text, prev, computed);
    let prev_str = line_str(text, prev);
    let prev_trim = prev_str.trim_start();
    if rules.comments.c_block
        && prev_trim.starts_with('*')
        && has_closing_star_slash(prev_trim)
        && comment::in_block_comment(text, prev)
    {
        base = block_base_indent(&base);
    }
    if opens_block(&prev_str, rules) {
        format!("{base}{unit}")
    } else {
        base
    }
}

/// Walk upward from `line` to find the line with the opening bracket matching
/// the outermost closer in `leading_closers`.
fn matching_opener_line(
    text: &Rope,
    line: usize,
    leading_closers: &[char],
    rules: IndentRules,
) -> Option<usize> {
    let mut need: Vec<char> = leading_closers.iter().rev().copied().collect();
    let floor = line.saturating_sub(MAX_MATCH_SCAN);
    for l in (floor..line).rev() {
        let code = strip_code(&line_str(text, l), rules);
        for c in code.chars().rev() {
            match c {
                '}' | ')' | ']' => need.push(c),
                '{' | '(' | '[' => {
                    if need.last().copied() == Some(matching_close(c)) {
                        need.pop();
                        if need.is_empty() {
                            return Some(l);
                        }
                    } else {
                        return None;
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// True if `before` ends with an opening bracket and `after` starts with its
/// matching closing bracket.
fn between_matching_brackets(before: &str, after: &str) -> bool {
    let Some(open) = before.trim_end().chars().last() else {
        return false;
    };
    let Some(close) = after.trim_start().chars().next() else {
        return false;
    };
    matches!((open, close), ('{', '}') | ('(', ')') | ('[', ']'))
}

/// True if `line` opens a new indentation level.
fn opens_block(line: &str, rules: IndentRules) -> bool {
    let code = strip_code(line, rules);
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return false;
    }
    let after_closes = trimmed.trim_start_matches(['}', ')', ']']);
    if net_brackets(after_closes) > 0 {
        return true;
    }
    if rules.colon_opens && trimmed.ends_with(':') {
        return true;
    }
    if rules.switch_case
        && trimmed.ends_with(':')
        && (trimmed.starts_with("case ") || trimmed == "default:")
    {
        return true;
    }
    keyword_opens(trimmed, rules.keyword_blocks)
}

/// Net count of opening brackets minus closing brackets in `code`.
fn net_brackets(code: &str) -> isize {
    let mut depth = 0isize;
    for c in code.chars() {
        match c {
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' => depth -= 1,
            _ => {}
        }
    }
    depth
}

/// True if `trimmed` opens a keyword-delimited block.
fn keyword_opens(trimmed: &str, kind: KeywordBlocks) -> bool {
    let first = first_word(trimmed);
    let last = last_word(trimmed);
    match kind {
        KeywordBlocks::None => false,
        KeywordBlocks::Ruby => {
            if last == "end" {
                return false;
            }
            last == "do"
                || trimmed.contains(" do |")
                || matches!(
                    first,
                    "def"
                        | "class"
                        | "module"
                        | "if"
                        | "unless"
                        | "while"
                        | "until"
                        | "for"
                        | "case"
                        | "begin"
                        | "else"
                        | "elsif"
                        | "when"
                        | "rescue"
                        | "ensure"
                )
        }
        KeywordBlocks::Lua => {
            if last == "end" {
                return false;
            }
            matches!(last, "then" | "do" | "else" | "repeat")
                || first == "function"
                || trimmed.starts_with("local function")
        }
        KeywordBlocks::Shell => matches!(last, "then" | "do" | "else"),
        KeywordBlocks::Fish => {
            last != "end"
                && matches!(
                    first,
                    "function" | "if" | "else" | "for" | "while" | "switch" | "begin" | "case"
                )
        }
    }
}

/// True if `trimmed` begins with a keyword that dedents one level.
fn dedents_line(trimmed: &str, rules: IndentRules) -> bool {
    let first = first_word(trimmed);
    if rules.colon_opens && matches!(first, "else" | "elif" | "except" | "finally") {
        return true;
    }
    match rules.keyword_blocks {
        KeywordBlocks::None => false,
        KeywordBlocks::Ruby => matches!(
            first,
            "end" | "else" | "elsif" | "when" | "rescue" | "ensure"
        ),
        KeywordBlocks::Lua => matches!(first, "end" | "else" | "elseif" | "until"),
        KeywordBlocks::Shell => matches!(first, "fi" | "done" | "else" | "elif" | "esac"),
        KeywordBlocks::Fish => matches!(first, "end" | "else" | "case"),
    }
}

/// Return the characters of `line` outside string literals and comments.
fn strip_code(line: &str, rules: IndentRules) -> String {
    let mut out = String::with_capacity(line.len());
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (byte, ch) = chars[i];
        let rest = &line[byte..];
        if rules.comments.c_block && rest.starts_with("/*") {
            i = skip_block_comment(&chars, i + 2);
            continue;
        }
        if rules.comments.line.iter().any(|m| rest.starts_with(m)) {
            break;
        }
        if ch == '"' || ch == '`' || (ch == '\'' && rules.single_quote_strings) {
            i = skip_quoted_chars(&chars, i + 1, ch);
            continue;
        }
        if ch == '\''
            && let Some(next) = skip_char_literal(&chars, i)
        {
            i = next;
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out
}

/// Advance past `*/` in `chars` starting after `/*`.
fn skip_block_comment(chars: &[(usize, char)], mut i: usize) -> usize {
    while i + 1 < chars.len() {
        if chars[i].1 == '*' && chars[i + 1].1 == '/' {
            return i + 2;
        }
        i += 1;
    }
    chars.len()
}

/// Advance past a closing `quote` char, respecting `\` escapes.
fn skip_quoted_chars(chars: &[(usize, char)], mut i: usize, quote: char) -> usize {
    while i < chars.len() {
        if chars[i].1 == '\\' {
            i += 2;
        } else if chars[i].1 == quote {
            return i + 1;
        } else {
            i += 1;
        }
    }
    chars.len()
}

/// If `chars[i]` starts a single-char literal (`'x'` or `'\n'`), return the
/// index after its closing quote. Leave Rust lifetimes (`'a`) untouched.
fn skip_char_literal(chars: &[(usize, char)], i: usize) -> Option<usize> {
    let (_, next) = *chars.get(i + 1)?;
    if next == '\\' {
        (chars.get(i + 3).map(|(_, c)| *c) == Some('\'')).then_some(i + 4)
    } else if next != '\'' {
        (chars.get(i + 2).map(|(_, c)| *c) == Some('\'')).then_some(i + 3)
    } else {
        None
    }
}

/// Remove one indent level from the end of `indent`.
fn dedent_once(indent: &str, tab: usize) -> String {
    let remove = dedent_width(indent, tab);
    indent.chars().skip(remove).collect()
}

/// How many leading chars `<` removes: one tab, or up to `tab` spaces.
fn dedent_width(blanks: &str, tab: usize) -> usize {
    if blanks.starts_with('\t') {
        return 1;
    }
    blanks
        .chars()
        .take(tab.max(1))
        .take_while(|&c| c == ' ')
        .count()
}

fn matching_close(open: char) -> char {
    match open {
        '{' => '}',
        '(' => ')',
        '[' => ']',
        _ => '\0',
    }
}

fn indent_of(text: &Rope, line: usize, computed: &BTreeMap<usize, String>) -> String {
    computed
        .get(&line)
        .cloned()
        .unwrap_or_else(|| leading_blanks(text, line))
}

fn prev_non_blank(text: &Rope, line: usize) -> Option<usize> {
    (0..line).rev().find(|&l| !is_blank(text, l))
}

fn is_blank(text: &Rope, line: usize) -> bool {
    line_str(text, line).trim().is_empty()
}

fn line_str(text: &Rope, line: usize) -> String {
    let start = text.line_to_char(line);
    let end = line_end_char(text, line);
    text.slice(start..end).to_string()
}

fn first_word(s: &str) -> &str {
    let end = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(s.len());
    &s[..end]
}

fn last_word(s: &str) -> &str {
    let s = s.trim_end_matches([';', ':']);
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    &s[s.trim_end_matches(word).len()..]
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUST: IndentRules = IndentRules {
        comments: CommentSyntax {
            line: &["///", "//!", "//"],
            c_block: true,
        },
        colon_opens: false,
        switch_case: false,
        single_quote_strings: false,
        keyword_blocks: KeywordBlocks::None,
    };

    const PYTHON: IndentRules = IndentRules {
        comments: CommentSyntax {
            line: &["#"],
            c_block: false,
        },
        colon_opens: true,
        switch_case: false,
        single_quote_strings: true,
        keyword_blocks: KeywordBlocks::None,
    };

    #[test]
    fn detect_spaces_tabs_and_empty() {
        assert_eq!(detect_indent(&Rope::from_str("")), None);
        assert_eq!(detect_indent(&Rope::from_str("a\nb\n")), None);
        assert_eq!(
            detect_indent(&Rope::from_str("fn f() {\n  if x {\n    a();\n  }\n}\n")),
            Some(DetectedIndent::Spaces(2))
        );
        assert_eq!(
            detect_indent(&Rope::from_str("fn f() {\n    let x = 1;\n}\n")),
            Some(DetectedIndent::Spaces(4))
        );
        assert_eq!(
            detect_indent(&Rope::from_str("func f() {\n\tif x {\n\t\ta()\n\t}\n}\n")),
            Some(DetectedIndent::Tabs)
        );
        // Block comment `*` lines do not skew 4-space detection.
        let with_comment = "fn f() {\n    /*\n     * note\n     */\n    let x = 1;\n}\n";
        assert_eq!(
            detect_indent(&Rope::from_str(with_comment)),
            Some(DetectedIndent::Spaces(4))
        );
    }

    #[test]
    fn strip_code_handles_strings_comments_and_lifetimes() {
        assert!(opens_block("fn f<'a>(x: &'a str) {", RUST));
        assert!(!opens_block("let c = '{';", RUST));
        assert!(!opens_block("let s = \"{\";", RUST));
        assert!(opens_block("if x { // comment", RUST));
        assert!(!opens_block("let x = 1; // {", RUST));
        assert!(!opens_block("s = 'hello {'", PYTHON));
        assert!(opens_block("def f(x): # comment", PYTHON));
    }

    #[test]
    fn reindent_nested_parens_and_block_comments() {
        let src = "fn f() {\nfoo(bar(\nbaz\n));\n/*\n* hi\n*/\nlet x = 1;\n}\n";
        let mut rope = Rope::from_str(src);
        let lines: Vec<usize> = (0..9).collect();
        let style = |_| LineIndent {
            rules: RUST,
            unit: "    ".into(),
            tab: 4,
        };
        let edits = reindent_edits(&rope, &lines, style, &|_| None);
        let cs = crate::core::changeset::ChangeSet::from_edits(rope.len_chars(), edits);
        cs.apply(&mut rope);
        assert_eq!(
            rope.to_string(),
            "fn f() {\n    foo(bar(\n        baz\n    ));\n    /*\n     * hi\n     */\n    let x = 1;\n}\n"
        );
    }

    #[test]
    fn closing_dedent_aligns_with_opener() {
        let rope = Rope::from_str("  fn f() {\n      ");
        let edit = closing_dedent(&rope, rope.len_chars(), '}', RUST);
        assert_eq!(
            edit,
            Some(Edit {
                start: 11,
                end: 17,
                text: Some("  }".into()),
            })
        );
    }
}
