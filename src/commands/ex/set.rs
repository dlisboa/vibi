//! `:set`: change options at runtime.
//!
//! `OPTION_SPECS` lists each option with its long and short name, its
//! kind, and functions to read and write the value in `Options`. The same
//! table drives `:set`, its completion and the reference docs.
//!
//! | Form | Action |
//! |---|---|
//! | `:set nu` | turn a bool option on |
//! | `:set nonu` | turn it off |
//! | `:set nu!`, `:set invnu` | toggle it |
//! | `:set ts=2` | set a number option |
//! | `:set ts?`, `:set nu?` | show the value |
//! | `:set` | list the on/off options and their state |
//!
//! `ft` and `filetype` are not in the table: the filetype belongs to the
//! buffer. `filetype::set_word` takes those words first.

use super::{ExArgs, ExCommand};
use crate::config::options::Options;
use crate::editor::Editor;
use crate::editor::document::Document;

/// The command of this module.
pub static COMMANDS: &[ExCommand] = &[ExCommand::new("set", "se", set)
    .with_doc("Set or show options: :set nu nonu nu! ts=2 ts? (alone: list on/off options)")
    .with_aliases(&["option"])
    .with_args()];

/// The value kinds of options.
#[derive(Debug, Clone, Copy)]
pub enum OptionKind {
    /// On or off.
    Bool(fn(&Options) -> bool, fn(&mut Options, bool)),
    /// A number.
    Number(fn(&Options) -> usize, fn(&mut Options, usize)),
}

/// One option.
#[derive(Debug, Clone, Copy)]
pub struct OptionSpec {
    /// The long name, as in Vim.
    pub name: &'static str,
    /// The short name.
    pub short: &'static str,
    /// The kind, with the accessors.
    pub kind: OptionKind,
    /// A one-line description.
    pub doc: &'static str,
}

/// All options that `:set` knows.
pub static OPTION_SPECS: [OptionSpec; 18] = [
    OptionSpec {
        name: "tabstop",
        short: "ts",
        kind: OptionKind::Number(|o| o.tab_width, |o, v| o.tab_width = v.max(1)),
        doc: "The width of a tab stop",
    },
    OptionSpec {
        name: "expandtab",
        short: "et",
        kind: OptionKind::Bool(|o| o.expand_tab, |o, v| o.expand_tab = v),
        doc: "<Tab> inserts spaces",
    },
    OptionSpec {
        name: "scrolloff",
        short: "so",
        kind: OptionKind::Number(|o| o.scrolloff, |o, v| o.scrolloff = v),
        doc: "Lines to keep above and below the cursor",
    },
    OptionSpec {
        name: "number",
        short: "nu",
        kind: OptionKind::Bool(|o| o.number, |o, v| o.number = v),
        doc: "Show line numbers",
    },
    OptionSpec {
        name: "relativenumber",
        short: "rnu",
        kind: OptionKind::Bool(|o| o.relative_number, |o, v| o.relative_number = v),
        doc: "Show relative line numbers",
    },
    OptionSpec {
        name: "cursorline",
        short: "cul",
        kind: OptionKind::Bool(|o| o.cursorline, |o, v| o.cursorline = v),
        doc: "Highlight the cursor line",
    },
    OptionSpec {
        name: "wrap",
        short: "wrap",
        kind: OptionKind::Bool(|o| o.soft_wrap, |o, v| o.soft_wrap = v),
        doc: "Wrap long lines across screen rows",
    },
    OptionSpec {
        name: "autopairs",
        short: "ap",
        kind: OptionKind::Bool(|o| o.autopairs, |o, v| o.autopairs = v),
        doc: "Insert the closing bracket or quote when you type the opening one",
    },
    OptionSpec {
        name: "autoformat",
        short: "af",
        kind: OptionKind::Bool(|o| o.auto_format, |o, v| o.auto_format = v),
        doc: "Format the buffer before saving",
    },
    OptionSpec {
        name: "mouse",
        short: "mouse",
        kind: OptionKind::Bool(|o| o.mouse, |o, v| o.mouse = v),
        doc: "Use the mouse: click, drag and wheel",
    },
    OptionSpec {
        name: "list",
        short: "list",
        kind: OptionKind::Bool(|o| o.show_whitespace, |o, v| o.show_whitespace = v),
        doc: "Show whitespace markers (spaces, tabs, line breaks)",
    },
    OptionSpec {
        name: "indentguides",
        short: "ig",
        kind: OptionKind::Bool(|o| o.indent_guides, |o, v| o.indent_guides = v),
        doc: "Show vertical indent guides",
    },
    OptionSpec {
        name: "matchbrackets",
        short: "mb",
        kind: OptionKind::Bool(|o| o.match_brackets, |o, v| o.match_brackets = v),
        doc: "Highlight matching brackets under the cursor",
    },
    OptionSpec {
        name: "colorcolumn",
        short: "cc",
        kind: OptionKind::Number(
            |o| o.colorcolumn.unwrap_or(0),
            |o, v| o.colorcolumn = (v > 0).then_some(v),
        ),
        doc: "Highlight a vertical guide column (0 disables)",
    },
    OptionSpec {
        name: "textwidth",
        short: "tw",
        kind: OptionKind::Number(
            |o| o.text_width.unwrap_or(0),
            |o, v| o.text_width = (v > 0).then_some(v),
        ),
        doc: "Maximum line width for hard-wrap and :reflow (0 disables)",
    },
    OptionSpec {
        name: "autowrap",
        short: "aw",
        kind: OptionKind::Bool(|o| o.auto_wrap, |o, v| o.auto_wrap = v),
        doc: "Hard-wrap lines while typing past textwidth",
    },
    OptionSpec {
        name: "editorconfig",
        short: "ec",
        kind: OptionKind::Bool(|o| o.editorconfig, |o, v| o.editorconfig = v),
        doc: "Load and apply .editorconfig files",
    },
    OptionSpec {
        name: "inlayhints",
        short: "ih",
        kind: OptionKind::Bool(|o| o.inlay_hints, |o, v| o.inlay_hints = v),
        doc: "Show LSP inlay hints inline",
    },
];

/// The option with long or short name `name`.
pub fn find_option(name: &str) -> Option<&'static OptionSpec> {
    OPTION_SPECS
        .iter()
        .find(|o| o.name == name || o.short == name)
}

fn set(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    if args.args.trim().is_empty() {
        let eff = effective_options(&editor.config.options, editor.current().1);
        editor.set_info(bool_listing(&eff));
        return Ok(());
    }
    let mut shown = Vec::new();
    for word in args.args.split_whitespace() {
        let result = match super::filetype::set_word(editor, word) {
            Some(result) => result,
            None => apply_word(editor, word),
        };
        if let Some(text) = result? {
            shown.push(text);
        }
    }
    if !shown.is_empty() {
        editor.set_info(shown.join("  "));
    }
    Ok(())
}

/// The options as they are in `doc`, with its own indent settings.
fn effective_options(opts: &Options, doc: &Document) -> Options {
    Options {
        tab_width: doc.effective_tab_width(opts),
        expand_tab: doc.effective_expand_tab(opts),
        ..opts.clone()
    }
}

/// What a `:set` word does to its option.
enum Change<'a> {
    /// `nu?`
    Show,
    /// `nu`, `nonu`
    Turn(bool),
    /// `nu!`, `invnu`
    Toggle,
    /// `ts=2`, with the text after `=`
    Assign(&'a str),
}

/// The option name in a `:set` word, and what the word does.
fn parse_word(word: &str) -> (&str, Change<'_>) {
    if let Some((name, value)) = word.split_once('=') {
        return (name, Change::Assign(value));
    }
    if let Some(name) = word.strip_suffix('?') {
        return (name, Change::Show);
    }
    if let Some(name) = word.strip_suffix('!').or_else(|| word.strip_prefix("inv")) {
        return (name, Change::Toggle);
    }
    match word.strip_prefix("no") {
        Some(name) if find_option(name).is_some() => (name, Change::Turn(false)),
        _ => (word, Change::Turn(true)),
    }
}

/// Apply one `:set` word. Return the text to show, if the word shows a
/// value.
fn apply_word(editor: &mut Editor, word: &str) -> Result<Option<String>, String> {
    let (name, change) = parse_word(word);
    let spec = find_option(name).ok_or_else(|| format!("E518: Unknown option: {word}"))?;
    let effective = effective_options(&editor.config.options, editor.current().1);
    match (spec.kind, change) {
        (OptionKind::Bool(_, write), Change::Turn(on)) => set_bool(editor, spec.name, write, on),
        (OptionKind::Bool(read, write), Change::Toggle) => {
            set_bool(editor, spec.name, write, !read(&effective));
        }
        (OptionKind::Bool(..), Change::Assign(_)) => {
            return Err(format!("E474: Invalid argument: {word}"));
        }
        (OptionKind::Number(_, write), Change::Assign(value)) => {
            let n = value
                .parse()
                .map_err(|_| format!("E521: Number required after =: {word}"))?;
            set_number(editor, spec.name, write, n);
        }
        // `:set ts` shows a number option too.
        (_, Change::Show) | (OptionKind::Number(..), _) => {
            return Ok(Some(show(&effective, spec)));
        }
    }
    Ok(None)
}

/// Set a number option. The tab stop is also a setting of the buffer, and
/// goes before its `.editorconfig`.
fn set_number(editor: &mut Editor, name: &str, write: fn(&mut Options, usize), n: usize) {
    write(&mut editor.config.options, n);
    if name == "tabstop" {
        let doc = editor.current_mut().1;
        doc.indent.tab_width = Some(n.max(1));
        doc.editorconfig.tab_width = None;
        doc.editorconfig.indent_size = None;
    }
}

/// Turn a bool option on or off, and update the state that depends on it.
fn set_bool(editor: &mut Editor, name: &str, write: fn(&mut Options, bool), on: bool) {
    let had_editorconfig = editor.config.options.editorconfig;
    write(&mut editor.config.options, on);
    match name {
        "expandtab" => {
            let doc = editor.current_mut().1;
            doc.indent.expand_tab = Some(on);
            doc.editorconfig.indent_style = None;
        }
        "editorconfig" if on && !had_editorconfig => {
            for doc in editor.docs.values_mut() {
                if doc.path.is_some() && doc.editorconfig.is_empty() {
                    doc.load_editorconfig();
                }
            }
        }
        "inlayhints" => editor.inlay_hints_override = false,
        _ => {}
    }
}

/// The on/off options, one per line: the state, the names and the
/// description. `:set` without arguments shows this.
///
/// ```text
/// on   autopairs      ap     Insert the closing bracket or quote ...
/// off  wrap           wrap   Wrap long lines across screen rows
/// ```
pub fn bool_listing(options: &Options) -> String {
    let rows: Vec<String> = OPTION_SPECS
        .iter()
        .filter_map(|spec| {
            let OptionKind::Bool(get, _) = spec.kind else {
                return None;
            };
            let state = if get(options) { "on " } else { "off" };
            Some(format!(
                "{state}  {:<14} {:<6} {}",
                spec.name, spec.short, spec.doc
            ))
        })
        .collect();
    format!(
        "On/off options: :set {{name}}  :set no{{name}}  :set {{name}}!\n{}",
        rows.join("\n")
    )
}

/// The option as `:set nu?` shows it: `number`, `nonumber`, `tabstop=4`.
fn show(options: &Options, spec: &OptionSpec) -> String {
    match spec.kind {
        OptionKind::Bool(get, _) => {
            if get(options) {
                spec.name.to_string()
            } else {
                format!("no{}", spec.name)
            }
        }
        OptionKind::Number(get, _) => format!("{}={}", spec.name, get(options)),
    }
}
