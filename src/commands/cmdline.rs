//! The command line: the `:`, `/` and `?` prompt on the last row.
//!
//! `open` starts command-line mode with a prefix. `handle_key` edits the
//! line and returns what the app must do next:
//!
//! | Key | Action |
//! |---|---|
//! | chars, `<BS>`, `<C-u>`, `<Left>`, `<Right>` | edit (`<BS>` on an empty line cancels) |
//! | `<Up>`, `<Down>` | history entries that start with the typed text |
//! | `<Tab>`, `<S-Tab>` | next or previous completion; the matches open in a grid |
//! | `<Up>` `<Down>` `<Left>` `<Right>` | in the grid: move in it (see `core::grid`) |
//! | `<CR>` | submit (and add to the history) |
//! | `<Esc>` | cancel |
//!
//! The prefix `<` is the tag prompt of surround (`siwt`), and `r` is the
//! rename prompt of the language server (`<Space>r`). They have no
//! history.
//!
//! `:` and the searches have separate histories of up to `HISTORY_LEN`
//! entries. Completion knows command names and aliases, file paths after
//! the file commands, buffer names after `:b`, option names after
//! `:set`, and help tags after `:help`. The matches are shown in a grid
//! above the line (`ui::completion_grid`).

use crate::command;
use crate::commands::ex::filetype::{DETECT, is_option_name};
use crate::commands::ex::{EX_COMMANDS, files::expand_path, find, set::OPTION_SPECS};
use crate::core::cycle;
use crate::editor::Editor;
use crate::editor::language::known_ids;
use crate::editor::message::{CmdLine, Completion, CompletionItem};
use crate::editor::mode::Mode;
use crate::input::key::{KeyCode, KeyEvent, Mods};

/// The most entries a history keeps.
const HISTORY_LEN: usize = 100;

command!(
    open_ex,
    "Open the command line for an ex command (:)",
    |cx| {
        open(cx.editor, ':');
    }
);

/// What the app does after a key in command-line mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Keep editing.
    Continue,
    /// Leave command-line mode without a command.
    Cancel,
    /// Run the line: the prefix and the text.
    Submit(char, String),
}

/// Start command-line mode with `prefix` (`:`, `/` or `?`).
pub fn open(editor: &mut Editor, prefix: char) {
    editor.cmdline = CmdLine {
        prefix,
        ..CmdLine::default()
    };
    editor.mode = Mode::Command;
    editor.message = None;
}

/// Start command-line mode with `prefix`, and with `text` in the line. The
/// cursor is after the text.
pub fn open_with(editor: &mut Editor, prefix: char, text: String) {
    open(editor, prefix);
    editor.cmdline.cursor = text.chars().count();
    editor.cmdline.text = text;
}

/// Edit the command line with one key.
pub fn handle_key(editor: &mut Editor, key: KeyEvent) -> Outcome {
    match (key.code, key.mods) {
        (KeyCode::Esc, _) => Outcome::Cancel,
        (KeyCode::Enter, _) => submit(editor),
        (KeyCode::Up | KeyCode::Down | KeyCode::Left | KeyCode::Right, Mods::NONE)
            if editor.cmdline.completion.is_some() =>
        {
            move_in_grid(editor, key.code)
        }
        (KeyCode::Up, _) => browse(editor, true),
        (KeyCode::Down, _) => browse(editor, false),
        (KeyCode::Tab, _) => complete(editor, true),
        (KeyCode::BackTab, _) => complete(editor, false),
        (KeyCode::Char('n'), Mods::CTRL) if editor.cmdline.completion.is_some() => {
            complete(editor, true)
        }
        (KeyCode::Char('p'), Mods::CTRL) if editor.cmdline.completion.is_some() => {
            complete(editor, false)
        }
        _ => {
            let line = &mut editor.cmdline;
            line.completion = None;
            line.history_index = None;
            edit(line, key)
        }
    }
}

/// Plain editing keys.
fn edit(line: &mut CmdLine, key: KeyEvent) -> Outcome {
    match (key.code, key.mods) {
        (KeyCode::Backspace, _) if line.text.is_empty() => return Outcome::Cancel,
        (KeyCode::Backspace, _) if line.cursor > 0 => {
            line.cursor -= 1;
            let byte = byte_index(&line.text, line.cursor);
            line.text.remove(byte);
        }
        (KeyCode::Char('u'), Mods::CTRL) => {
            line.text = line.text.chars().skip(line.cursor).collect();
            line.cursor = 0;
        }
        (KeyCode::Left, _) => line.cursor = line.cursor.saturating_sub(1),
        (KeyCode::Right, _) => line.cursor = (line.cursor + 1).min(line.text.chars().count()),
        _ => {
            if let Some(c) = key.plain_char() {
                let byte = byte_index(&line.text, line.cursor);
                line.text.insert(byte, c);
                line.cursor += 1;
            }
        }
    }
    Outcome::Continue
}

/// `<CR>`: add the line to its history and submit it.
fn submit(editor: &mut Editor) -> Outcome {
    let (prefix, text) = (editor.cmdline.prefix, editor.cmdline.text.clone());
    if !text.is_empty() && matches!(prefix, ':' | '/' | '?') {
        let history = history_mut(editor, prefix);
        history.retain(|entry| *entry != text);
        history.push(text.clone());
        let excess = history.len().saturating_sub(HISTORY_LEN);
        history.drain(..excess);
    }
    Outcome::Submit(prefix, text)
}

fn history_mut(editor: &mut Editor, prefix: char) -> &mut Vec<String> {
    if prefix == ':' {
        &mut editor.cmd_history
    } else {
        &mut editor.search_history
    }
}

/// `<Up>` (`older`) or `<Down>`: the next history entry that starts with
/// the text typed before browsing. Past the newest entry, the typed text.
fn browse(editor: &mut Editor, older: bool) -> Outcome {
    let prefix = editor.cmdline.prefix;
    if editor.cmdline.history_index.is_none() {
        editor.cmdline.typed = editor.cmdline.text.clone();
    }
    let typed = editor.cmdline.typed.clone();
    let history = history_mut(editor, prefix).clone();
    let at = editor.cmdline.history_index.unwrap_or(history.len());
    let found = if older {
        (0..at).rev().find(|&i| history[i].starts_with(&typed))
    } else {
        (at + 1..history.len()).find(|&i| history[i].starts_with(&typed))
    };
    let line = &mut editor.cmdline;
    match (found, older) {
        (Some(i), _) => {
            line.history_index = Some(i);
            line.text.clone_from(&history[i]);
        }
        (None, false) => {
            line.history_index = None;
            line.text = typed;
        }
        (None, true) => {}
    }
    line.cursor = line.text.chars().count();
    Outcome::Continue
}

/// `<Tab>` (`forward`) or `<S-Tab>`: replace the word before the cursor
/// with the next or previous match.
fn complete(editor: &mut Editor, forward: bool) -> Outcome {
    if editor.cmdline.completion.is_none() {
        let before: String = editor
            .cmdline
            .text
            .chars()
            .take(editor.cmdline.cursor)
            .collect();
        let Some((start, title, items)) = candidates(editor, &before) else {
            return Outcome::Continue;
        };
        let index = if forward { 0 } else { items.len() - 1 };
        editor.cmdline.completion = Some(Completion {
            items,
            index,
            start,
            title,
            typed: before[start..].to_string(),
        });
    } else if let Some(c) = editor.cmdline.completion.as_mut() {
        c.index = cycle::step(c.index, c.items.len(), forward);
    }
    show_completion(editor);
    Outcome::Continue
}

/// An arrow key while the grid is open: `<Up>` and `<Down>` go to the
/// previous and the next match, `<Left>` and `<Right>` to the column
/// before and after, in the same row (`core::grid::Grid`).
fn move_in_grid(editor: &mut Editor, code: KeyCode) -> Outcome {
    let (w, h) = (editor.views_area.w, editor.views_area.h.saturating_add(1));
    if let Some(c) = editor.cmdline.completion.as_mut() {
        let grid = c.grid(w, h);
        c.index = match code {
            KeyCode::Up => cycle::step(c.index, c.items.len(), false),
            KeyCode::Down => cycle::step(c.index, c.items.len(), true),
            KeyCode::Left => grid.left(c.index),
            _ => grid.right(c.index),
        };
    }
    show_completion(editor);
    Outcome::Continue
}

fn show_completion(editor: &mut Editor) {
    let Some(c) = editor.cmdline.completion.clone() else {
        return;
    };
    let line = &mut editor.cmdline;
    line.text.truncate(c.start);
    line.text.push_str(&c.items[c.index].text);
    line.cursor = line.text.chars().count();
}

/// The matches for the text before the cursor: where the word starts, what
/// the matches are, for the title of the grid, and the matches. Only the
/// `:` line completes.
fn candidates(editor: &Editor, before: &str) -> Option<(usize, &'static str, Vec<CompletionItem>)> {
    if editor.cmdline.prefix != ':' {
        return None;
    }
    let (start, (title, items)) = match before.rfind(' ') {
        None => (0, ("commands", command_names(before))),
        Some(space) => {
            let (command, word) = (&before[..space], &before[space + 1..]);
            let command = command.split_whitespace().next().and_then(find)?;
            (space + 1, argument_candidates(editor, command.name, word)?)
        }
    };
    (!items.is_empty()).then_some((start, title, items))
}

/// Command names and aliases that start with `word`, with their docs. The
/// aliases with a capital (`:Files`, `:bNext`, which are there for the
/// habit of Vim users) are in the list only if `word` has a capital too.
/// The list is sorted without regard to case.
fn command_names(word: &str) -> Vec<CompletionItem> {
    let capitals = word.chars().any(char::is_uppercase);
    let mut items: Vec<CompletionItem> = EX_COMMANDS
        .iter()
        .flat_map(|c| {
            std::iter::once(c.name)
                .chain(c.aliases.iter().copied())
                .map(move |n| (n, c.doc))
        })
        .filter(|(n, _)| {
            n.starts_with(word)
                && n.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
                && (capitals || !n.chars().any(char::is_uppercase))
        })
        .map(|(n, doc)| CompletionItem {
            text: n.to_string(),
            doc: Some(doc.to_string()),
        })
        .collect();
    items.sort_by(|a, b| {
        let (x, y) = (a.text.to_lowercase(), b.text.to_lowercase());
        x.cmp(&y).then_with(|| a.text.cmp(&b.text))
    });
    items.dedup_by(|a, b| a.text == b.text);
    items
}

fn plain_items(names: Vec<String>) -> Vec<CompletionItem> {
    names
        .into_iter()
        .map(|text| CompletionItem { text, doc: None })
        .collect()
}

/// What the argument of `command` is, and the values that match `word`.
/// `None` if the argument has no completion.
fn argument_candidates(
    editor: &Editor,
    command: &str,
    word: &str,
) -> Option<(&'static str, Vec<CompletionItem>)> {
    let matches = match command {
        "edit" | "enew" | "write" | "split" | "vsplit" | "read" | "cd" | "args" => {
            ("files", plain_items(path_candidates(word)))
        }
        "buffer" | "bdelete" => ("buffers", plain_items(buffer_candidates(editor, word))),
        "help" => ("help tags", plain_items(help_candidates(editor, word))),
        "set" => set_candidates(word),
        "filetype" => ("filetypes", plain_items(filetype_candidates(word))),
        _ => return None,
    };
    Some(matches)
}

/// The paths of the buffers that contain `word`.
fn buffer_candidates(editor: &Editor, word: &str) -> Vec<String> {
    editor
        .docs
        .values()
        .filter_map(|d| d.path.as_ref())
        .map(|p| p.display().to_string())
        .filter(|n| n.contains(word))
        .collect()
}

/// The help tags that start with `word`, or with one char and `word` (as
/// `:w` for `w`). The shortest is first.
fn help_candidates(editor: &Editor, word: &str) -> Vec<String> {
    let mut names: Vec<String> = super::help::tags(&editor.config.keys)
        .into_iter()
        .map(|(tag, _)| tag)
        .filter(|t| t.starts_with(word) || t.get(1..).is_some_and(|rest| rest.starts_with(word)))
        .collect();
    names.sort_by_key(String::len);
    names
}

/// The values of a `:set` word: the language ids after `ft=`, else the
/// option names.
fn set_candidates(word: &str) -> (&'static str, Vec<CompletionItem>) {
    match word.split_once('=') {
        Some((name, id)) if is_option_name(name) => {
            let words = known_ids()
                .into_iter()
                .filter(|known| known.starts_with(id))
                .map(|known| format!("{name}={known}"))
                .collect();
            ("filetypes", plain_items(words))
        }
        _ => ("options", option_candidates(word)),
    }
}

/// The options whose names start with `word`, with their docs.
fn option_candidates(word: &str) -> Vec<CompletionItem> {
    OPTION_SPECS
        .iter()
        .filter(|o| o.name.starts_with(word))
        .map(|o| CompletionItem {
            text: o.name.to_string(),
            doc: Some(o.doc.to_string()),
        })
        .collect()
}

/// `detect` and the known language ids that start with `word`.
fn filetype_candidates(word: &str) -> Vec<String> {
    std::iter::once(DETECT)
        .chain(known_ids())
        .filter(|id| id.starts_with(word))
        .map(str::to_string)
        .collect()
}

/// Files and directories that start with `word`. Directories end with `/`.
/// Hidden entries need a `.` in `word`.
fn path_candidates(word: &str) -> Vec<String> {
    let (dir_text, prefix) = match word.rfind('/') {
        Some(i) => (&word[..=i], &word[i + 1..]),
        None => ("", word),
    };
    let dir = if dir_text.is_empty() {
        std::path::PathBuf::from(".")
    } else {
        expand_path(dir_text)
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let visible = prefix.starts_with('.') || !name.starts_with('.');
            let slash = if e.path().is_dir() { "/" } else { "" };
            (name.starts_with(prefix) && visible).then(|| format!("{dir_text}{name}{slash}"))
        })
        .collect();
    out.sort();
    out
}

/// The byte index of char `at` in `s`.
fn byte_index(s: &str, at: usize) -> usize {
    s.char_indices().nth(at).map_or(s.len(), |(i, _)| i)
}
