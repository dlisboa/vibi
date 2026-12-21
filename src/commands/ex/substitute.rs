//! `:s/pattern/replacement/flags`, and `:&`, `:&&`, `&`.
//!
//! The delimiter is the first char after `s` (`/`, `#`, …). An empty
//! pattern uses the last search. Flags:
//!
//! | Flag | Meaning |
//! |---|---|
//! | `g` | all matches in a line, not only the first |
//! | `i` / `I` | ignore case / match case (overrides smartcase) |
//! | `c` | confirm each match: `y` `n` `a` `q` `l` (the app handles the keys) |
//! | `n` | only count the matches |
//!
//! In the replacement: `&` and `\0` (the match), `\1`–`\9` (groups), `~`
//! (the previous replacement), `\r` and `\n` (a line break), `\u` `\l`
//! (case of the next char), `\U` `\L` … `\E` `\e` (case of the text up to
//! `\E`), `\&` and `\\` (the chars themselves).
//!
//! All edits are one changeset, so one `u` undoes the whole `:s`.

use regex::Captures;

use super::ExArgs;
use super::range::LineRange;
use crate::core::changeset::{ChangeSet, Edit};
use crate::core::cursor::Cursor;
use crate::core::position::{last_line, line_end_char};
use crate::core::search::{Pattern, slice_text};
use crate::editor::{ConfirmState, Editor, SearchState, SubstituteState};

/// The flags of a substitute.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SubFlags {
    /// `g`
    pub global: bool,
    /// `i` (`Some(true)`) or `I` (`Some(false)`).
    pub ignore_case: Option<bool>,
    /// `c`
    pub confirm: bool,
    /// `n`
    pub count_only: bool,
}

/// Compute planned `:s` edits for `cmdline` restricted to `visible` lines,
/// without modifying `editor`. Returns empty when `cmdline` is not a `:s`
/// command or the regex is incomplete/invalid.
pub fn preview_edits(editor: &Editor, cmdline: &str, visible: std::ops::Range<usize>) -> Vec<Edit> {
    let (range_text, rest) = super::range::split(cmdline);
    let parsed = super::parser::parse_command(rest);
    let is_sub = super::find(&parsed.name).is_some_and(|c| c.name == "substitute");
    if !is_sub || parsed.args.len() < 2 {
        return Vec::new();
    }
    let Ok(range_opt) = super::evaluate_range(editor, range_text) else {
        return Vec::new();
    };
    let line = super::cursor_line(editor);
    let raw = range_opt.unwrap_or(LineRange {
        start: line,
        end: line,
    });
    let vis_end = visible.end.saturating_sub(1);
    if raw.end < visible.start || raw.start > vis_end {
        return Vec::new();
    }
    let pad = 16usize;
    let range = LineRange {
        start: raw.start.max(visible.start.saturating_sub(pad)),
        end: raw.end.min(vis_end.saturating_add(pad)),
    };
    let (pattern_str, replacement, flags) = parse(&parsed.args);
    let source = if pattern_str.is_empty() {
        let Some(prev) = editor.search.as_ref() else {
            return Vec::new();
        };
        prev.pattern.source().to_string()
    } else {
        pattern_str
    };
    let case = match flags.ignore_case {
        Some(true) => "\\c",
        Some(false) => "\\C",
        None => "",
    };
    let Ok(pattern) = Pattern::new(&format!("{source}{case}")) else {
        return Vec::new();
    };
    let state = SubstituteState {
        source,
        replacement,
        flags,
    };
    plan(editor, range, &pattern, &state).edits
}

/// `:s`. With no argument, repeat the last substitute without its flags.
///
/// # Errors
///
/// Returns `E35` without a pattern, `E383` for a bad pattern, `E486` if
/// nothing matches.
pub fn substitute(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let range = args.lines(editor);
    if args.args.is_empty() {
        return repeat(editor, range, false);
    }
    let (pattern, replacement, flags) = parse(&args.args);
    let source = if pattern.is_empty() {
        editor
            .search
            .as_ref()
            .map(|s| s.pattern.source().to_string())
            .ok_or("E35: No previous regular expression")?
    } else {
        pattern
    };
    let state = SubstituteState {
        source,
        replacement,
        flags,
    };
    run(editor, range, &state)
}

/// `:&` (no flags) and `:&&` (same flags): repeat the last substitute.
///
/// # Errors
///
/// As `substitute`.
pub fn repeat_substitute(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let range = args.lines(editor);
    repeat(editor, range, args.args.starts_with('&'))
}

fn repeat(editor: &mut Editor, range: LineRange, keep_flags: bool) -> Result<(), String> {
    let mut state = editor
        .last_substitute
        .clone()
        .ok_or("E35: No previous regular expression")?;
    if !keep_flags {
        state.flags = SubFlags::default();
    }
    run(editor, range, &state)
}

/// Split `/pat/rep/flags`. Missing parts are empty.
fn parse(args: &str) -> (String, String, SubFlags) {
    let mut chars = args.chars();
    let delim = chars.next().unwrap_or('/');
    let rest: String = chars.collect();
    let parts = split_unescaped(&rest, delim);
    let flags = parts
        .get(2)
        .map_or_else(SubFlags::default, |f| parse_flags(f));
    (
        parts.first().cloned().unwrap_or_default(),
        parts.get(1).cloned().unwrap_or_default(),
        flags,
    )
}

/// Split at `delim`, except after a backslash. An escaped delimiter loses
/// its backslash; other escapes stay.
fn split_unescaped(s: &str, delim: char) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == delim && parts.len() < 3 {
            parts.push(String::new());
            continue;
        }
        let part = parts.last_mut().expect("parts is never empty");
        if c != '\\' {
            part.push(c);
            continue;
        }
        match chars.next() {
            Some(n) if n == delim => part.push(n),
            Some(n) => {
                part.push('\\');
                part.push(n);
            }
            None => part.push('\\'),
        }
    }
    parts
}

fn parse_flags(s: &str) -> SubFlags {
    let mut flags = SubFlags::default();
    for c in s.chars() {
        match c {
            'g' => flags.global = true,
            'i' => flags.ignore_case = Some(true),
            'I' => flags.ignore_case = Some(false),
            'c' => flags.confirm = true,
            'n' => flags.count_only = true,
            _ => {}
        }
    }
    flags
}

/// Run a substitute on `range`. Store it for `:&`, and its pattern as the
/// last search.
fn run(editor: &mut Editor, range: LineRange, state: &SubstituteState) -> Result<(), String> {
    let case = match state.flags.ignore_case {
        Some(true) => "\\c",
        Some(false) => "\\C",
        None => "",
    };
    let pattern = Pattern::new(&format!("{}{case}", state.source))?;
    editor.last_substitute = Some(state.clone());
    editor.last_replacement = Some(state.replacement.clone());
    editor.registers.last_search.clone_from(&state.source);
    editor.search = Some(SearchState {
        pattern: Pattern::new(&state.source)?,
        forward: true,
    });
    editor.hlsearch = true;
    let plan = plan(editor, range, &pattern, state);
    if plan.edits.is_empty() {
        return Err(format!("E486: Pattern not found: {}", state.source));
    }
    if state.flags.count_only {
        editor.set_info(format!(
            "{} matches on {} lines",
            plan.edits.len(),
            plan.lines
        ));
    } else if state.flags.confirm {
        start_confirm(editor, plan.edits);
    } else {
        apply(editor, plan.edits, plan.lines);
    }
    Ok(())
}

/// The planned edits: one per match, and the number of lines with a match.
struct Plan {
    edits: Vec<Edit>,
    lines: usize,
}

/// Find matches across `range` (supporting multiline patterns) and build
/// their replacements. Without `g`, keep only the first match starting on
/// each line.
fn plan(editor: &Editor, range: LineRange, pattern: &Pattern, state: &SubstituteState) -> Plan {
    let text = &editor.current().1.text;
    let end_line = range.end.min(last_line(text));
    if range.start > end_line {
        return Plan {
            edits: Vec::new(),
            lines: 0,
        };
    }
    let range_start = text.line_to_char(range.start);
    let range_end = line_end_char(text, end_line);
    let base_byte = text.char_to_byte(range_start);
    let content = slice_text(text, range_start, range_end);
    let previous = editor.last_replacement.clone().unwrap_or_default();
    let mut edits = Vec::new();
    let mut lines = 0;
    let mut last_matched_line = None;
    for caps in pattern.regex().captures_iter(&content) {
        let m = caps.get(0).expect("group 0 is the match");
        let start = text.byte_to_char(base_byte + m.start());
        let match_line = text.char_to_line(start);
        if !state.flags.global && last_matched_line == Some(match_line) {
            continue;
        }
        if last_matched_line != Some(match_line) {
            lines += 1;
            last_matched_line = Some(match_line);
        }
        let end = text.byte_to_char(base_byte + m.end());
        edits.push(Edit {
            start,
            end,
            text: Some(expand(&state.replacement, &caps, &previous)),
        });
    }
    Plan { edits, lines }
}

/// Apply the edits as one changeset. Put the cursor on the first non-blank
/// char of the last changed line.
pub fn apply(editor: &mut Editor, edits: Vec<Edit>, lines: usize) {
    let count = edits.len();
    let Some(last) = edits.last().map(|e| e.start) else {
        return;
    };
    let (view, doc) = editor.current_mut();
    doc.apply(
        ChangeSet::from_edits(doc.text.len_chars(), edits),
        &mut view.cursors,
    );
    let line = doc
        .text
        .char_to_line(last.min(doc.text.len_chars()))
        .min(last_line(&doc.text));
    let pos = crate::commands::first_non_blank_at(&doc.text, doc.text.line_to_char(line));
    *view.cursors.primary_mut() = Cursor::at(pos);
    if count > 1 {
        editor.set_info(format!("{count} substitutions on {lines} lines"));
    }
}

/// Start the `c` flag: the app asks for each match.
fn start_confirm(editor: &mut Editor, edits: Vec<Edit>) {
    let accepted = vec![false; edits.len()];
    editor.confirm = Some(ConfirmState {
        edits,
        index: 0,
        accepted,
    });
    show_confirm(editor);
}

/// Put the cursor on the current match and show the question.
pub fn show_confirm(editor: &mut Editor) {
    let Some(state) = editor.confirm.as_ref() else {
        return;
    };
    let Some(edit) = state.edits.get(state.index) else {
        return;
    };
    let (start, replacement) = (edit.start, edit.text.clone().unwrap_or_default());
    editor.current_mut().0.cursors = crate::core::cursor::Cursors::single(start);
    editor.set_info(format!("replace with {replacement} (y/n/a/q/l)?"));
}

/// Expand the replacement template for one match.
fn expand(template: &str, caps: &Captures<'_>, previous: &str) -> String {
    let mut out = String::new();
    let mut case = CaseState::default();
    let mut chars = template.chars();
    while let Some(c) = chars.next() {
        match c {
            '&' => case.push_str(&mut out, caps.get(0).map_or("", |m| m.as_str())),
            '~' => case.push_str(&mut out, previous),
            '\\' => match chars.next() {
                Some(d @ '0'..='9') => {
                    let group = usize::from(d as u8 - b'0');
                    case.push_str(&mut out, caps.get(group).map_or("", |m| m.as_str()));
                }
                Some('r' | 'n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('u') => case.next = Some(true),
                Some('l') => case.next = Some(false),
                Some('U') => case.until_e = Some(true),
                Some('L') => case.until_e = Some(false),
                Some('E' | 'e') => case.until_e = None,
                Some(other) => case.push(&mut out, other),
                None => out.push('\\'),
            },
            other => case.push(&mut out, other),
        }
    }
    out
}

/// The case changes that `\u`, `\l`, `\U`, `\L` ask for.
#[derive(Debug, Default)]
struct CaseState {
    next: Option<bool>,
    until_e: Option<bool>,
}

impl CaseState {
    fn push(&mut self, out: &mut String, c: char) {
        let upper = self.next.take().or(self.until_e);
        match upper {
            Some(true) => out.extend(c.to_uppercase()),
            Some(false) => out.extend(c.to_lowercase()),
            None => out.push(c),
        }
    }

    fn push_str(&mut self, out: &mut String, s: &str) {
        for c in s.chars() {
            self.push(out, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_parts_and_escaped_delimiter() {
        let (p, r, f) = parse("/a\\/b/c/gi");
        assert_eq!((p.as_str(), r.as_str()), ("a/b", "c"));
        assert!(f.global && f.ignore_case == Some(true));
        let (p, r, _) = parse("#x#y");
        assert_eq!((p.as_str(), r.as_str()), ("x", "y"));
    }
}
