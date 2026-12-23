//! Ex commands: the `:` command line.
//!
//! A line has three parts: a range, a command name (with an optional `!`)
//! and arguments.
//!
//! ```text
//! :'<,'>s/a/b/g     range "'<,'>", name "s", args "/a/b/g"
//! :w! out.txt       no range, name "w", bang, args "out.txt"
//! :42               a range alone: go to the last line of the range
//! ```
//!
//! Each command has a vi name, a minimum abbreviation and readable aliases
//! (ADR 0005). `find` matches a typed name:
//!
//! 1. the name is equal to an alias, or
//! 2. `abbrev` is a prefix of the typed name, and the typed name is a
//!    prefix of `name`.
//!
//! So `:w`, `:wri`, `:write` all match `write`, and `:write-quit` matches
//! `wq`. Errors are messages for the user.

pub mod args;
pub mod buffers;
pub mod files;
pub mod filetype;
pub mod help;
pub mod lines;
pub mod lsp;
pub mod parser;
pub mod range;
pub mod set;
pub mod shell;
pub mod substitute;
pub mod windows;

use std::sync::LazyLock;

use crate::commands::first_non_blank_at;
use crate::core::cursor::Cursor;
use crate::editor::Editor;
use parser::parse_command;
use range::{LineRange, RangeCtx};

/// The arguments of one ex command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExArgs {
    /// True if the user typed `!` after the name.
    pub bang: bool,
    /// The text after the name.
    pub args: String,
    /// The range, if the user typed one.
    pub range: Option<LineRange>,
}

impl ExArgs {
    /// The range, or the cursor line if there is none.
    pub fn lines(&self, editor: &Editor) -> LineRange {
        self.range.unwrap_or_else(|| {
            let line = cursor_line(editor);
            LineRange {
                start: line,
                end: line,
            }
        })
    }
}

/// The signature of an ex command. An error is a message for the user.
pub type ExFn = fn(&mut Editor, &ExArgs) -> Result<(), String>;

/// One ex command. See the module doc for the matching rule.
#[derive(Debug, Clone, Copy)]
pub struct ExCommand {
    /// The vi name.
    pub name: &'static str,
    /// The shortest accepted prefix of `name`.
    pub abbrev: &'static str,
    /// Readable names, as in Helix.
    pub aliases: &'static [&'static str],
    /// A one-line description, for completion and the reference docs.
    pub doc: &'static str,
    /// True if the command accepts `!`.
    pub bang: bool,
    /// True if the command accepts arguments.
    pub takes_args: bool,
    /// The function.
    pub run: ExFn,
}

/// The commands that are hidden. The code of each one stays where it is,
/// but nothing can run it, and it is not in `EX_COMMANDS`: `find`, the
/// completion, the command picker, `:help` and the generated reference
/// do not see it. To bring a command back, delete its name here (and
/// move its help page back from `help/hidden/`). To remove it for good,
/// delete its code too.
pub const HIDDEN: [&str; 3] = ["copen", "cnext", "cprevious"];

/// All ex commands, hidden or not, in match order. Only the code that
/// lists the hidden commands should use this: use `EX_COMMANDS`.
pub static ALL_COMMANDS: LazyLock<Vec<ExCommand>> = LazyLock::new(|| {
    let misc = [ExCommand {
        name: "nohlsearch",
        abbrev: "noh",
        aliases: &["clear", "clear-search-highlight"],
        doc: "Hide the search highlight until the next search",
        bang: false,
        takes_args: false,
        run: nohlsearch,
    }];
    [
        files::COMMANDS.as_slice(),
        lines::COMMANDS.as_slice(),
        shell::COMMANDS.as_slice(),
        windows::COMMANDS.as_slice(),
        buffers::COMMANDS.as_slice(),
        args::COMMANDS.as_slice(),
        set::COMMANDS.as_slice(),
        filetype::COMMANDS.as_slice(),
        lsp::COMMANDS.as_slice(),
        lsp::FEATURE_COMMANDS.as_slice(),
        help::COMMANDS.as_slice(),
        crate::commands::pickers::EX_PICKER_COMMANDS.as_slice(),
        misc.as_slice(),
    ]
    .concat()
});

/// The ex commands that work, in match order. `docs/reference/ex-commands.md`
/// is generated from it.
pub static EX_COMMANDS: LazyLock<Vec<ExCommand>> = LazyLock::new(|| {
    ALL_COMMANDS
        .iter()
        .filter(|c| !HIDDEN.contains(&c.name))
        .copied()
        .collect()
});

/// The hidden commands, in the order of `HIDDEN`.
pub fn hidden_commands() -> Vec<&'static ExCommand> {
    HIDDEN
        .iter()
        .filter_map(|name| ALL_COMMANDS.iter().find(|c| c.name == *name))
        .collect()
}

/// The command that `name` selects, if any.
pub fn find(name: &str) -> Option<&'static ExCommand> {
    if name.is_empty() {
        return None;
    }
    EX_COMMANDS.iter().find(|c| {
        c.aliases.contains(&name) || (name.starts_with(c.abbrev) && c.name.starts_with(name))
    })
}

/// Run one ex command line. Errors go to the message line.
pub fn execute(editor: &mut Editor, line: &str) {
    if let Err(message) = run(editor, line) {
        editor.set_error(message);
    }
}

fn run(editor: &mut Editor, line: &str) -> Result<(), String> {
    let line = line.trim_start().trim_start_matches(':');
    let (range_text, rest) = range::split(line);
    let range = evaluate_range(editor, range_text)?;
    let parsed = parse_command(rest);
    if parsed.name.is_empty() {
        if let Some(range) = range {
            goto_line(editor, range.end);
        }
        return Ok(());
    }
    let command = find(&parsed.name)
        .ok_or_else(|| format!("E492: Not an editor command: {}", parsed.name))?;
    if parsed.bang && !command.bang {
        return Err("E477: No ! allowed".to_string());
    }
    if !parsed.args.is_empty() && !command.takes_args {
        return Err("E488: Trailing characters".to_string());
    }
    if crate::commands::modifiable::ex_changes_text(command.name, range.is_some())
        && !editor.current().1.modifiable
    {
        editor.failed = true;
        return Err(crate::editor::NOT_MODIFIABLE.to_string());
    }
    (command.run)(
        editor,
        &ExArgs {
            bang: parsed.bang,
            args: parsed.args,
            range,
        },
    )
}

pub(super) fn evaluate_range(editor: &Editor, text: &str) -> Result<Option<LineRange>, String> {
    let (_, doc) = editor.current();
    let ctx = RangeCtx {
        text: &doc.text,
        line: cursor_line(editor),
        marks: &doc.marks,
        last_search: editor.search.as_ref().map(|s| &s.pattern),
    };
    range::evaluate(text, &ctx)
}

pub(super) fn cursor_line(editor: &Editor) -> usize {
    let (view, doc) = editor.current();
    doc.text
        .char_to_line(view.cursors.primary().pos.min(doc.text.len_chars()))
        .min(crate::core::position::last_line(&doc.text))
}

/// `:N`: go to line `line` (counted from 0), on its first non-blank char.
fn goto_line(editor: &mut Editor, line: usize) {
    editor.push_jump();
    let (view, doc) = editor.current_mut();
    let pos = first_non_blank_at(&doc.text, doc.text.line_to_char(line));
    *view.cursors.primary_mut() = Cursor::at(pos);
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]
fn nohlsearch(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    editor.hlsearch = false;
    Ok(())
}
