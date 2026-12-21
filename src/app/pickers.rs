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
use crate::core::position::clamp_normal;
use crate::editor::document::DocId;
use crate::editor::layout::Dir;
use crate::editor::lsp_state::Severity;
use crate::editor::quickfix::QuickfixItem;
use crate::editor::{Editor, PickerRequest};
use crate::event::Event;
use crate::job::{self, Job, Sink, Waker};
use crate::term::backend::Backend;
use crate::ui::picker::{MAX_ROWS, Open, Picker, PickerItem, PreviewTarget};
use crate::ui::undo_tree::UndoTree;

/// The most matches of the workspace symbol scan.
const SYMBOL_LIMIT: usize = 500;

/// Action performed when a picker entry is accepted.
#[derive(Debug, Clone)]
enum EntryAction {
    OpenFile {
        path: PathBuf,
        line: usize,
        col: usize,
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
    /// A location of a goto (`gr`, `gd`): like `OpenFile`, and the line
    /// is centered at the next frame.
    Location {
        path: PathBuf,
        line: usize,
        col: usize,
    },
}

/// One item in any built-in picker.
#[derive(Debug, Clone)]
struct Entry {
    label: String,
    /// The severity of a diagnostic, for the color of the row.
    severity: Option<Severity>,
    preview: Option<PreviewTarget>,
    action: EntryAction,
}

impl PickerItem for Entry {
    fn text(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.label)
    }

    fn preview(&self) -> Option<PreviewTarget> {
        self.preview.clone()
    }

    fn severity(&self) -> Option<Severity> {
        self.severity
    }

    fn muted_len(&self) -> usize {
        match self.action {
            EntryAction::OpenFile { .. } | EntryAction::Location { .. } => {
                location_len(&self.label)
            }
            _ => 0,
        }
    }

    fn on_accept(&self, ed: &mut Editor, how: Open) {
        split_for(ed, how);
        match &self.action {
            EntryAction::ExCommand(name) => {
                cmdline::open(ed, ':');
                ed.cmdline.text.clone_from(name);
                ed.cmdline.cursor = name.chars().count();
            }
            EntryAction::JumpListPos(pos) => go_to_pos(ed, *pos),
            action => ed.with_jump(|ed| accept_jump(ed, action)),
        }
    }
}

/// Accept an entry that moves the cursor. `on_accept` runs it in
/// `Editor::with_jump`, so the old place goes to the jump list.
fn accept_jump(ed: &mut Editor, action: &EntryAction) {
    match action {
        EntryAction::OpenFile { path, line, col } | EntryAction::Location { path, line, col } => {
            if let Err(err) = ed.open_path(path) {
                return ed.set_error(err);
            }
            jump_to_line_col(ed, *line, *col);
            ed.center_pending |= matches!(action, EntryAction::Location { .. });
        }
        EntryAction::OpenPath(path) => {
            if let Err(err) = ed.open_path(path) {
                ed.set_error(err);
            }
        }
        EntryAction::SwitchBuffer(doc_id) => ed.show_doc(*doc_id),
        EntryAction::JumpPos(pos) | EntryAction::JumpListPos(pos) => go_to_pos(ed, *pos),
        EntryAction::ExCommand(_) => {}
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

/// Put the cursor on 0-based `line` and `col`, clamped to the text.
pub(super) fn jump_to_line_col(ed: &mut Editor, line: usize, col: usize) {
    let (view, doc) = ed.current_mut();
    let max_line = doc.text.len_lines().saturating_sub(1);
    let target_line = line.min(max_line);
    let pos = doc.text.line_to_char(target_line) + col;
    view.cursors = Cursors::single(clamp_normal(&doc.text, pos));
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
        if let PickerRequest::Grep(pattern) = request {
            // Live grep: the picker searches again for each change of its query.
            let wake = self.waker();
            let search = move |query: &str| grep_job(&cwd, query, wake.clone());
            self.layers.remove("picker");
            self.layers
                .push(Box::new(Picker::live("grep", &pattern, search)));
            return;
        }
        if request == PickerRequest::UndoTree {
            return self.open_undo_tree();
        }
        if request == PickerRequest::Files {
            let job = file_job(&self.file_lister, &cwd, self.waker());
            self.layers.remove("picker");
            self.layers.push(Box::new(Picker::with_job("files", job)));
            return;
        }
        if request == PickerRequest::DocumentSymbols {
            if self.has_capable_server("documentSymbolProvider") {
                self.editor
                    .lsp_requests
                    .push(crate::editor::lsp_state::LspRequest::DocumentSymbols);
                return;
            }
            return self.open_syntax_symbols();
        }
        let (title, items) = match request {
            PickerRequest::Buffers => ("buffers", buffer_entries(&self.editor)),
            PickerRequest::Diagnostics => ("diagnostics", diagnostic_entries(&self.editor)),
            PickerRequest::ExCommands => ("commands", command_entries()),
            PickerRequest::Jumplist => ("jumplist", jumplist_entries(&self.editor)),
            PickerRequest::Recent => ("recent files", recent_entries(&self.editor, &cwd)),
            PickerRequest::WorkspaceSymbols => {
                ("workspace symbols", workspace_symbol_entries(&cwd))
            }
            PickerRequest::DocumentSymbols
            | PickerRequest::Grep(_)
            | PickerRequest::Files
            | PickerRequest::UndoTree => return,
        };
        if items.is_empty() {
            self.editor.set_info(format!("No {title} found"));
            return;
        }
        self.layers.remove("picker");
        self.layers.push(Box::new(Picker::new(title, items)));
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
            self.layers.remove("undo-tree");
            self.layers.push(Box::new(tree));
        }
    }

    /// Open the document symbol picker with LSP symbols, falling back to
    /// tree-sitter symbols if `symbols` is empty.
    pub(super) fn open_document_symbols(&mut self, doc_id: DocId, symbols: Vec<(usize, String)>) {
        if self.editor.current().1.id != doc_id {
            return;
        }
        if symbols.is_empty() {
            return self.open_syntax_symbols();
        }
        let doc = self.editor.current().1;
        let items = symbols
            .into_iter()
            .map(|(pos, name)| {
                let line = doc.text.char_to_line(pos.min(doc.text.len_chars()));
                let preview = doc.path.as_ref().map(|p| PreviewTarget::File {
                    path: p.clone(),
                    line,
                });
                Entry {
                    severity: None,
                    label: format!("{}: {name}", line + 1),
                    preview,
                    action: EntryAction::JumpPos(pos),
                }
            })
            .collect();
        self.layers.remove("picker");
        self.layers.push(Box::new(Picker::new("symbols", items)));
    }

    /// Open the document symbol picker using tree-sitter syntax nodes.
    pub(super) fn open_syntax_symbols(&mut self) {
        let items = doc_symbol_entries(&self.editor);
        if items.is_empty() {
            self.editor.set_info("No symbols found");
            return;
        }
        self.layers.remove("picker");
        self.layers.push(Box::new(Picker::new("symbols", items)));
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
                Entry {
                    severity: None,
                    label: format!("{path}:{}:{} {}", item.line + 1, item.col + 1, item.text),
                    preview: Some(PreviewTarget::File {
                        path: item.path.clone(),
                        line: item.line,
                    }),
                    action: EntryAction::Location {
                        path: item.path.clone(),
                        line: item.line,
                        col: item.col,
                    },
                }
            })
            .collect();
        self.layers.remove("picker");
        self.layers.push(Box::new(Picker::new(title, entries)));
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
            let preview = doc.path.as_ref().map_or_else(
                || Some(PreviewTarget::Text(doc.text.to_string())),
                |p| {
                    Some(PreviewTarget::File {
                        path: p.clone(),
                        line: 0,
                    })
                },
            );
            Entry {
                severity: None,
                label: format!("{name}{flag}"),
                preview,
                action: EntryAction::SwitchBuffer(doc.id),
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
        .map(|path| Entry {
            severity: None,
            label: short_path(path, root, home.as_deref()),
            preview: Some(PreviewTarget::File {
                path: path.clone(),
                line: 0,
            }),
            action: EntryAction::OpenPath(path.clone()),
        })
        .collect()
}

fn diagnostic_entries(editor: &Editor) -> Vec<Entry> {
    let mut out = Vec::new();
    for doc in editor.docs.values() {
        let name = doc.display_name();
        for d in &doc.diagnostics {
            let pos = d.range.0.min(doc.text.len_chars());
            let line = doc.text.char_to_line(pos);
            let col = pos - doc.text.line_to_char(line);
            let sev = match d.severity {
                Severity::Error => "E",
                Severity::Warning => "W",
                Severity::Info => "I",
                Severity::Hint => "H",
            };
            let severity = Some(d.severity);
            let msg = d.message.lines().next().unwrap_or("");
            let preview = doc.path.as_ref().map_or_else(
                || Some(PreviewTarget::Text(d.message.clone())),
                |p| {
                    Some(PreviewTarget::File {
                        path: p.clone(),
                        line,
                    })
                },
            );
            let action =
                doc.path
                    .as_ref()
                    .map_or(EntryAction::JumpPos(pos), |p| EntryAction::OpenFile {
                        path: p.clone(),
                        line,
                        col,
                    });
            out.push(Entry {
                severity,
                label: format!("{name}:{}:{} [{sev}] {msg}", line + 1, col + 1),
                preview,
                action,
            });
        }
    }
    out
}

fn command_entries() -> Vec<Entry> {
    EX_COMMANDS
        .iter()
        .map(|c| Entry {
            severity: None,
            label: format!(":{}", c.name),
            preview: Some(PreviewTarget::Text(c.doc.to_string())),
            action: EntryAction::ExCommand(c.name.to_string()),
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
            let p = j.pos.min(doc.text.len_chars());
            let line = doc.text.char_to_line(p);
            let text = doc.text.line(line).to_string();
            let preview = doc.path.as_ref().map(|path| PreviewTarget::File {
                path: path.clone(),
                line,
            });
            Entry {
                severity: None,
                label: format!("{}: {}", line + 1, text.trim()),
                preview,
                action: EntryAction::JumpListPos(p),
            }
        })
        .collect()
}

/// Extract function and class definitions from the buffer's syntax tree.
fn doc_symbol_entries(editor: &Editor) -> Vec<Entry> {
    let doc = editor.current().1;
    let Some(syntax) = &doc.syntax else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for kind in [
        crate::core::textobject::SyntaxObject::Function,
        crate::core::textobject::SyntaxObject::Class,
    ] {
        for pos in crate::syntax::objects::all_starts(syntax, &doc.text, kind) {
            let line = doc.text.char_to_line(pos);
            let snippet = doc.text.line(line).to_string();
            let preview = doc.path.as_ref().map(|p| PreviewTarget::File {
                path: p.clone(),
                line,
            });
            out.push(Entry {
                severity: None,
                label: format!("{}: {}", line + 1, snippet.trim()),
                preview,
                action: EntryAction::JumpPos(pos),
            });
        }
    }
    out.sort_by_key(|e| match e.action {
        EntryAction::JumpPos(p) => p,
        _ => 0,
    });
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
    let line_idx = lnum.saturating_sub(1);
    let col_idx = col.saturating_sub(1);
    let full = cwd.join(file);
    Some(Entry {
        severity: None,
        label: format!("{file}:{lnum}:{col} {text}"),
        preview: Some(PreviewTarget::File {
            path: full.clone(),
            line: line_idx,
        }),
        action: EntryAction::OpenFile {
            path: full,
            line: line_idx,
            col: col_idx,
        },
    })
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
                let entry = Entry {
                    severity: None,
                    label: format!("{}:{}:{} {}", rel.display(), i + 1, col + 1, line.trim()),
                    preview: Some(PreviewTarget::File {
                        path: full.clone(),
                        line: i,
                    }),
                    action: EntryAction::OpenFile {
                        path: full.clone(),
                        line: i,
                        col,
                    },
                };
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
