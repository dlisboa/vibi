//! Build and open `Picker` layers for `Editor::picker_request`.
//!
//! The file picker and live grep get their items from a job on a worker
//! thread (`job`, `file_list`). The other pickers build their items at
//! once.

use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use regex::RegexBuilder;

use super::App;
use super::file_list::{file_job, list_paths};
use crate::commands::cmdline;
use crate::commands::edit::set_history_cursors;
use crate::commands::ex::EX_COMMANDS;
use crate::core::cursor::Cursors;
use crate::core::position::{Pos, char_to_pos, clamp_normal};
use crate::core::textobject::SyntaxObject;
use crate::editor::document::{DocId, Document};
use crate::editor::layout::Dir;
use crate::editor::lsp_state::{Diagnostic, Severity};
use crate::editor::quickfix::QuickfixItem;
use crate::editor::{Editor, PickerRequest};
use crate::event::Event;
use crate::job::{self, Job, Sink, Waker};
use crate::syntax::objects::all_starts;
use crate::term::backend::Backend;
use crate::ui::picker::{MAX_ROWS, Open, Picker, PickerItem, PreviewTarget};
use crate::ui::undo_tree::UndoTree;

/// The most matches of the workspace symbol scan.
const SYMBOL_LIMIT: usize = 500;

/// Action performed when a picker entry is accepted.
#[derive(Debug, Clone)]
enum EntryAction {
    /// Open a file at a place. With `center`, the line is centered at the
    /// next frame, as for a goto (`gr`, `gd`).
    OpenFile {
        path: PathBuf,
        line: usize,
        col: usize,
        center: bool,
    },
    SwitchBuffer(DocId),
    /// Open a file and keep the cursor of a document that is open already.
    OpenPath(PathBuf),
    /// A place in the current buffer, for example a symbol.
    JumpPos(usize),
    /// An entry of the jumplist picker. Unlike `JumpPos`, it adds no new
    /// entry to the jump list.
    JumpListPos(usize),
    ExCommand(String),
}

/// One item in any built-in picker.
#[derive(Debug, Clone)]
struct Entry {
    label: String,
    /// The severity of a diagnostic, for the color of the row.
    severity: Option<Severity>,
    /// The preview of an action that names no file. The preview of the
    /// other actions is the file.
    preview: Option<PreviewTarget>,
    action: EntryAction,
}

impl Entry {
    fn new(label: String, action: EntryAction) -> Self {
        Self {
            label,
            severity: None,
            preview: None,
            action,
        }
    }

    /// The line of `doc` that holds `pos`, shown as `12: text`.
    fn for_line(doc: &Document, pos: usize, action: EntryAction) -> Self {
        let line = doc.text.char_to_line(pos);
        let text = doc.text.line(line).to_string();
        Self {
            preview: file_preview(doc, line),
            ..Self::new(format!("{}: {}", line + 1, text.trim()), action)
        }
    }
}

/// The preview of the file of `doc` at `line`, if it has a file.
fn file_preview(doc: &Document, line: usize) -> Option<PreviewTarget> {
    let path = doc.path.clone()?;
    Some(PreviewTarget::File { path, line })
}

impl PickerItem for Entry {
    fn text(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.label)
    }

    fn preview(&self) -> Option<PreviewTarget> {
        let (path, line) = match &self.action {
            EntryAction::OpenFile { path, line, .. } => (path, *line),
            EntryAction::OpenPath(path) => (path, 0),
            _ => return self.preview.clone(),
        };
        Some(PreviewTarget::File {
            path: path.clone(),
            line,
        })
    }

    fn severity(&self) -> Option<Severity> {
        self.severity
    }

    fn muted_len(&self) -> usize {
        match self.action {
            EntryAction::OpenFile { .. } => location_len(&self.label),
            _ => 0,
        }
    }

    fn on_accept(&self, ed: &mut Editor, how: Open) {
        split_for(ed, how);
        match &self.action {
            EntryAction::OpenFile {
                path,
                line,
                col,
                center,
            } => {
                let opened = ed.with_jump(|ed| open_at(ed, path, *line, *col));
                ed.center_pending |= opened && *center;
            }
            EntryAction::OpenPath(path) => ed.with_jump(|ed| {
                if let Err(err) = ed.open_path(path) {
                    ed.set_error(err);
                }
            }),
            EntryAction::SwitchBuffer(doc) => ed.with_jump(|ed| ed.show_doc(*doc)),
            EntryAction::JumpPos(pos) => ed.with_jump(|ed| go_to_pos(ed, *pos)),
            EntryAction::JumpListPos(pos) => go_to_pos(ed, *pos),
            EntryAction::ExCommand(name) => cmdline::open_with(ed, ':', name.clone()),
        }
    }
}

/// Put a single cursor at `pos` in the current buffer.
fn go_to_pos(ed: &mut Editor, pos: usize) {
    let (view, doc) = ed.current_mut();
    view.cursors = Cursors::single(clamp_normal(&doc.text, pos));
}

/// `<CR>` in the `:undo` picker: go to `revision` of `doc`, if it is
/// still the focused document. The jump closes an open step first
/// (`History::jump`).
fn jump_to_revision(ed: &mut Editor, doc: DocId, revision: usize) {
    if ed.current().1.id != doc || !ed.check_modifiable() {
        return;
    }
    let (view, document) = ed.current_mut();
    if let Some(cursors) = document.jump_to_revision(revision) {
        set_history_cursors(view, document, cursors);
    }
}

/// Split the window first if `how` asks for a split.
pub(super) fn split_for(ed: &mut Editor, how: Open) {
    match how {
        Open::Current => {}
        Open::Split => {
            ed.split(Dir::Horizontal, None);
        }
        Open::VSplit => {
            ed.split(Dir::Vertical, None);
        }
    }
}

/// Open `path` and put the cursor on 0-based `line` and `col`, clamped to
/// the text. If vibi cannot open the file, show the error and return false.
pub(super) fn open_at(ed: &mut Editor, path: &Path, line: usize, col: usize) -> bool {
    if let Err(err) = ed.open_path(path) {
        ed.set_error(err);
        return false;
    }
    let text = &ed.current().1.text;
    let line = line.min(text.len_lines().saturating_sub(1));
    go_to_pos(ed, text.line_to_char(line) + col);
    true
}

impl<B: Backend> App<B> {
    /// Open any picker requested by commands during the last event.
    pub(super) fn handle_picker_request(&mut self) {
        let Some(request) = self.editor.picker_request.take() else {
            return;
        };
        // The project root of the focused document, not the working
        // directory: see `editor::root`.
        let cwd = self.editor.project_root();
        let (title, items) = match request {
            PickerRequest::Files => {
                let job = file_job(&self.file_lister, &cwd, self.waker());
                return self.layers.replace(Picker::with_job("files", job));
            }
            PickerRequest::Grep(pattern) => {
                // Live grep: the picker searches again for each change of its query.
                let wake = self.waker();
                let search = move |query: &str| grep_job(&cwd, query, wake.clone());
                return self.layers.replace(Picker::live("grep", &pattern, search));
            }
            PickerRequest::UndoTree => return self.open_undo_tree(),
            PickerRequest::Buffers => ("buffers", buffer_entries(&self.editor)),
            PickerRequest::Diagnostics => ("diagnostics", diagnostic_entries(&self.editor)),
            PickerRequest::ExCommands => ("commands", command_entries()),
            PickerRequest::Jumplist => ("jumplist", jumplist_entries(&self.editor)),
            PickerRequest::Recent => ("recent files", recent_entries(&self.editor, &cwd)),
            PickerRequest::DocumentSymbols => ("symbols", doc_symbol_entries(&self.editor)),
            PickerRequest::WorkspaceSymbols => {
                ("workspace symbols", workspace_symbol_entries(&cwd))
            }
        };
        if items.is_empty() {
            self.editor.set_info(format!("No {title} found"));
            return;
        }
        self.layers.replace(Picker::new(title, items));
    }

    /// `:undo`: open the undo tree of the focused document. The ages in
    /// it are measured with the app clock.
    fn open_undo_tree(&mut self) {
        let doc = self.editor.current().1.id;
        if self.editor.current().1.history.is_empty() {
            self.editor.set_info("No changes to show");
            return;
        }
        let now = self.clock.now();
        if let Some(tree) = UndoTree::new(&self.editor, doc, now, jump_to_revision) {
            self.layers.replace(tree);
        }
    }

    /// Open a picker of the locations of a goto (`gr`, `gd`, ...). Each row
    /// is `path:line:col text`, with the path relative to the project root,
    /// or to the home directory (`~`).
    pub(super) fn open_locations(&mut self, title: &str, items: &[QuickfixItem]) {
        let root = self.editor.project_root();
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let entries = items
            .iter()
            .map(|item| {
                let path = short_path(&item.path, &root, home.as_deref());
                let label = format!("{path}:{}:{} {}", item.line + 1, item.col + 1, item.text);
                let action = EntryAction::OpenFile {
                    path: item.path.clone(),
                    line: item.line,
                    col: item.col,
                    center: true,
                };
                Entry::new(label, action)
            })
            .collect();
        self.layers.replace(Picker::new(title, entries));
    }

    /// A waker for the background jobs of the layers: it sends `Event::Job` on
    /// the event channel, if the app has one.
    pub(super) fn waker(&self) -> Option<Waker> {
        let events = self.events.clone()?;
        Some(Waker::new(move || {
            let _ = events.send(Event::Job);
        }))
    }
}

/// The length in chars of the `path:line:col` at the start of `label`: up
/// to the end of the second number. 0 if there is none.
fn location_len(label: &str) -> usize {
    let chars: Vec<char> = label.chars().collect();
    let numbers_at = |from: usize| {
        let digits = chars[from..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count();
        (digits > 0).then_some(from + digits)
    };
    (0..chars.len())
        .filter(|&i| chars[i] == ':')
        .find_map(|i| {
            let line_end = numbers_at(i + 1)?;
            (chars.get(line_end) == Some(&':')).then_some(())?;
            numbers_at(line_end + 1)
        })
        .unwrap_or(0)
}

/// `path` relative to `root`, else with the home directory as `~`.
fn short_path(path: &Path, root: &Path, home: Option<&Path>) -> String {
    if let Ok(rel) = path.strip_prefix(root) {
        return rel.display().to_string();
    }
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rel) => format!("~/{}", rel.display()),
        None => path.display().to_string(),
    }
}

fn buffer_entries(editor: &Editor) -> Vec<Entry> {
    editor
        .docs
        .values()
        .map(|doc| {
            let name = doc
                .path
                .as_ref()
                .map_or_else(|| doc.display_name(), |p| p.display().to_string());
            let flag = if doc.is_modified() { " [+]" } else { "" };
            let text = || PreviewTarget::Text(doc.text.to_string());
            Entry {
                preview: Some(file_preview(doc, 0).unwrap_or_else(text)),
                ..Entry::new(format!("{name}{flag}"), EntryAction::SwitchBuffer(doc.id))
            }
        })
        .collect()
}

/// The files of `editor.recent_files` that still exist, most recent
/// first. Each row is the path relative to `root`, or to `~`.
fn recent_entries(editor: &Editor, root: &Path) -> Vec<Entry> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    editor
        .recent_files
        .iter()
        .filter(|path| path.is_file())
        .map(|path| {
            let label = short_path(path, root, home.as_deref());
            Entry::new(label, EntryAction::OpenPath(path.clone()))
        })
        .collect()
}

fn diagnostic_entries(editor: &Editor) -> Vec<Entry> {
    let docs = editor.docs.values();
    docs.flat_map(|doc| doc.diagnostics.iter().map(|d| diagnostic_entry(doc, d)))
        .collect()
}

/// `name:line:col [E] message`, with the first line of the message.
fn diagnostic_entry(doc: &Document, d: &Diagnostic) -> Entry {
    let pos = d.range.0.min(doc.text.len_chars());
    let Pos { line, col } = char_to_pos(&doc.text, pos);
    let letter = match d.severity {
        Severity::Error => "E",
        Severity::Warning => "W",
        Severity::Info => "I",
        Severity::Hint => "H",
    };
    let name = doc.display_name();
    let message = d.message.lines().next().unwrap_or("");
    let label = format!("{name}:{}:{} [{letter}] {message}", line + 1, col + 1);
    let action = match &doc.path {
        Some(path) => EntryAction::OpenFile {
            path: path.clone(),
            line,
            col,
            center: false,
        },
        None => EntryAction::JumpPos(pos),
    };
    Entry {
        severity: Some(d.severity),
        preview: Some(PreviewTarget::Text(d.message.clone())),
        ..Entry::new(label, action)
    }
}

fn command_entries() -> Vec<Entry> {
    EX_COMMANDS
        .iter()
        .map(|c| Entry {
            preview: Some(PreviewTarget::Text(c.doc.to_string())),
            ..Entry::new(
                format!(":{}", c.name),
                EntryAction::ExCommand(c.name.to_string()),
            )
        })
        .collect()
}

fn jumplist_entries(editor: &Editor) -> Vec<Entry> {
    let doc = editor.current().1;
    editor
        .jumps
        .iter()
        .rev()
        .filter(|j| j.doc == doc.id)
        .map(|j| {
            let pos = j.pos.min(doc.text.len_chars());
            Entry::for_line(doc, pos, EntryAction::JumpListPos(pos))
        })
        .collect()
}

/// Extract function and class definitions from the buffer's syntax tree.
fn doc_symbol_entries(editor: &Editor) -> Vec<Entry> {
    let doc = editor.current().1;
    let Some(syntax) = &doc.syntax else {
        return Vec::new();
    };
    let mut starts: Vec<usize> = [SyntaxObject::Function, SyntaxObject::Class]
        .into_iter()
        .flat_map(|kind| all_starts(syntax, &doc.text, kind))
        .collect();
    starts.sort_unstable();
    let mut out: Vec<Entry> = starts
        .into_iter()
        .map(|pos| Entry::for_line(doc, pos, EntryAction::JumpPos(pos)))
        .collect();
    out.dedup_by(|a, b| a.label == b.label);
    out
}

/// Scan workspace files for top-level symbols with a regex (the fallback
/// when no workspace/symbol LSP query is active).
fn workspace_symbol_entries(cwd: &Path) -> Vec<Entry> {
    let pattern = r"^\s*(pub\s+)?(fn|struct|enum|trait|class|def|func)\s+\w+";
    job::collect(SYMBOL_LIMIT, |sink| grep_into(cwd, pattern, sink))
}

/// Start live grep for `pattern` on a worker thread. It keeps at most
/// `MAX_ROWS` matches.
fn grep_job(cwd: &Path, pattern: &str, wake: Option<Waker>) -> Job<Entry> {
    let (cwd, pattern) = (cwd.to_path_buf(), pattern.to_string());
    job::spawn(wake, MAX_ROWS, move |sink| grep_into(&cwd, &pattern, sink))
}

/// Grep the files under `cwd` with `rg --vimgrep`, or with an in-process
/// regex scan if `rg` is not installed. Stop when `sink` is full or
/// cancelled.
fn grep_into(cwd: &Path, pattern: &str, sink: &Sink<Entry>) {
    let mut rg = Command::new("rg");
    rg.args([
        "--vimgrep",
        "--smart-case",
        "--max-count=200",
        "--",
        pattern,
    ])
    .current_dir(cwd);
    let found = sink.lines(&mut rg, |line| {
        parse_vimgrep(cwd, line).is_none_or(|entry| sink.add(entry))
    });
    if found.is_err() {
        regex_grep(cwd, pattern, sink);
    }
}

fn parse_vimgrep(cwd: &Path, line: &str) -> Option<Entry> {
    let mut parts = line.splitn(4, ':');
    let file = parts.next()?;
    let lnum: usize = parts.next()?.parse().ok()?;
    let col: usize = parts.next()?.parse().ok()?;
    let text = parts.next()?.trim();
    let label = format!("{file}:{lnum}:{col} {text}");
    let action = EntryAction::OpenFile {
        path: cwd.join(file),
        line: lnum.saturating_sub(1),
        col: col.saturating_sub(1),
        center: false,
    };
    Some(Entry::new(label, action))
}

fn regex_grep(cwd: &Path, pattern: &str, sink: &Sink<Entry>) {
    let smart_ci = !pattern.chars().any(char::is_uppercase);
    let Ok(re) = RegexBuilder::new(pattern)
        .case_insensitive(smart_ci)
        .build()
    else {
        return;
    };
    list_paths(cwd, sink, false, &mut |rel| {
        let full = cwd.join(&rel);
        let Ok(content) = fs::read_to_string(&full) else {
            return !sink.is_cancelled();
        };
        for (i, line) in content.lines().enumerate() {
            if let Some(m) = re.find(line) {
                let col = line[..m.start()].chars().count();
                let (rel, text) = (rel.display(), line.trim());
                let label = format!("{rel}:{}:{} {text}", i + 1, col + 1);
                let action = EntryAction::OpenFile {
                    path: full.clone(),
                    line: i,
                    col,
                    center: false,
                };
                let entry = Entry::new(label, action);
                if !sink.add(entry) {
                    return false;
                }
            }
        }
        true
    });
}

#[cfg(test)]
mod tests {
    use super::location_len;

    #[test]
    fn the_location_is_the_path_line_and_column() {
        assert_eq!(
            location_len("src/a.rs:12:5 let x = 1;"),
            "src/a.rs:12:5".len()
        );
        assert_eq!(location_len("~/x.rb:1:1"), "~/x.rb:1:1".len());
        assert_eq!(location_len("a.rs:3:9 [E] x"), "a.rs:3:9".len());
        assert_eq!(location_len("a: 12:34 text"), 0);
        assert_eq!(location_len("no location"), 0);
        assert_eq!(location_len("é.rs:4:2 x"), "é.rs:4:2".chars().count());
    }
}
