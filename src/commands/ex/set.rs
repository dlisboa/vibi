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
pub static COMMANDS: [ExCommand; 1] = [ExCommand {
    name: "set",
    abbrev: "se",
    aliases: &["option"],
    doc: "Set or show options: :set nu nonu nu! ts=2 ts? (alone: list on/off options)",
    bang: false,
    takes_args: true,
    run: set,
}];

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
pub static OPTION_SPECS: [OptionSpec; 17] = [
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
            None => apply_editor(editor, word),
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

/// Global options with the current document's effective indent overrides.
fn effective_options(opts: &Options, doc: &Document) -> Options {
    Options {
        tab_width: doc.effective_tab_width(opts),
        expand_tab: doc.effective_expand_tab(opts),
        ..opts.clone()
    }
}

/// Apply one `:set` word against global options and buffer-local overrides.
fn apply_editor(editor: &mut Editor, word: &str) -> Result<Option<String>, String> {
    let unknown = || format!("E518: Unknown option: {word}");
    if let Some((name, value)) = word.split_once('=') {
        let spec = find_option(name).ok_or_else(unknown)?;
        let OptionKind::Number(_, set_val) = spec.kind else {
            return Err(format!("E474: Invalid argument: {word}"));
        };
        let n = value
            .parse()
            .map_err(|_| format!("E521: Number required after =: {word}"))?;
        set_val(&mut editor.config.options, n);
        if spec.name == "tabstop" {
            let doc = editor.current_mut().1;
            doc.indent.tab_width = Some(n.max(1));
            doc.editorconfig.tab_width = None;
            doc.editorconfig.indent_size = None;
        }
        return Ok(None);
    }
    if let Some(name) = word.strip_suffix('?') {
        let spec = find_option(name).ok_or_else(unknown)?;
        return Ok(Some(show_effective(editor, spec)));
    }
    let (name, change) = bool_change(word);
    let spec = find_option(name).ok_or_else(unknown)?;
    match spec.kind {
        OptionKind::Bool(get, set_val) => {
            let cur = if spec.name == "expandtab" {
                editor.doc_expand_tab(editor.current().1)
            } else {
                get(&editor.config.options)
            };
            let was_ec = editor.config.options.editorconfig;
            let next = change.unwrap_or(!cur);
            set_val(&mut editor.config.options, next);
            after_bool_set(editor, spec.name, next, was_ec);
        }
        OptionKind::Number(..) => return Ok(Some(show_effective(editor, spec))),
    }
    Ok(None)
}

/// Sync buffer-local indent and `.editorconfig` overrides after a bool `:set`.
fn after_bool_set(editor: &mut Editor, name: &str, next: bool, was_ec: bool) {
    if name == "expandtab" {
        let doc = editor.current_mut().1;
        doc.indent.expand_tab = Some(next);
        doc.editorconfig.indent_style = None;
    } else if name == "editorconfig" && !was_ec && editor.config.options.editorconfig {
        for doc in editor.docs.values_mut() {
            if doc.path.is_some() && doc.editorconfig.is_empty() {
                doc.load_editorconfig();
            }
        }
    } else if name == "inlayhints" {
        editor.inlay_hints_override = false;
    }
}

/// Show the effective value of `spec` for the current buffer.
fn show_effective(editor: &Editor, spec: &OptionSpec) -> String {
    let doc = editor.current().1;
    let options = &editor.config.options;
    match spec.name {
        "tabstop" => format!("tabstop={}", doc.effective_tab_width(options)),
        "expandtab" => {
            if doc.effective_expand_tab(options) {
                "expandtab".to_string()
            } else {
                "noexpandtab".to_string()
            }
        }
        _ => show(options, spec),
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

/// `nu` → on, `nonu` → off, `nu!` and `invnu` → toggle (`None`).
fn bool_change(word: &str) -> (&str, Option<bool>) {
    if let Some(name) = word.strip_suffix('!') {
        return (name, None);
    }
    if let Some(name) = word.strip_prefix("inv") {
        return (name, None);
    }
    match word.strip_prefix("no") {
        Some(name) if find_option(name).is_some() => (name, Some(false)),
        _ => (word, Some(true)),
    }
}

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
