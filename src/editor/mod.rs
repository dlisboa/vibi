//! The editor state: documents, views, the mode and the message line.
//!
//! `Editor` holds all state that commands change. The UI reads it to draw
//! a frame. See `docs/architecture.md`.

mod arglist;
pub mod document;
pub mod editorconfig;
mod embedded;
mod filetype;
pub mod git;
pub mod indent;
pub mod inlay;
pub mod jumplist;
pub mod language;
pub mod last_visual;
pub mod layout;
pub mod lsp_state;
pub mod marks;
pub mod message;
pub mod mode;
pub mod noted;
pub mod quickfix;
pub mod recent;
pub mod recovery;
pub mod register;
pub mod root;
pub mod view;

use std::collections::BTreeMap;

use crate::config::Config;
use crate::core::changeset::Edit;
use crate::core::cursor::Cursors;
use crate::core::motion::CharSearch;
use crate::core::rect::Rect;
use crate::core::search::Pattern;
use crate::core::surround::Delimiters;
use document::{DocId, Document};
use inlay::VisualLine;
pub use jumplist::Jump;
use layout::{Dir, Layout};
use message::{CmdLine, Level, Message};
use mode::Mode;
use register::Registers;
use view::{View, ViewId};

/// The text typed in one insert session, for a count: `3ihi<Esc>`
/// inserts `hi` two more times on `<Esc>`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InsertSession {
    /// The count of the command that started insert mode.
    pub count: usize,
    /// Text to insert before each repeat: a line break and the indent for
    /// `o` and `O`, else empty.
    pub repeat_prefix: String,
    /// The text typed in this session.
    pub typed: String,
    /// Keep only the primary cursor after the session (block `I` and `A`).
    pub collapse_on_exit: bool,
}

/// The last `/` or `?` search, for `n`, `N` and the highlight.
#[derive(Debug, Clone)]
pub struct SearchState {
    /// The compiled pattern. `Pattern::source` is the text as typed.
    pub pattern: Pattern,
    /// True for `/`, false for `?`.
    pub forward: bool,
}

/// The last `:s`, for `:s`, `:&`, `:&&` and `&`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubstituteState {
    /// The pattern as typed.
    pub source: String,
    /// The replacement template.
    pub replacement: String,
    /// The flags.
    pub flags: crate::commands::ex::substitute::SubFlags,
}

/// A `:s///c` in progress: the planned edits and the answers so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmState {
    /// One edit per match, in text order.
    pub edits: Vec<crate::core::changeset::Edit>,
    /// The match that the question is about.
    pub index: usize,
    /// The answer for each match: true to replace it.
    pub accepted: Vec<bool>,
}

/// What the language servers are busy with, for the spinner in the status
/// line. The spinner shows that there is work, not what it is: the
/// messages of a server change too fast to read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LspActivity {
    /// The work-done progress that has begun and not ended, as
    /// `<server>:<token>`.
    pub tokens: Vec<String>,
    /// True while a server has started and has not answered `initialize`.
    pub starting: bool,
    /// The spinner frame. `App::tick` advances it while the servers are busy.
    pub frame: usize,
}

impl LspActivity {
    /// True if the spinner shows.
    pub fn is_busy(&self) -> bool {
        self.starting || !self.tokens.is_empty()
    }
}

/// A picker that a command asks `App` to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerRequest {
    /// Files in the workspace (`<Space>f`, `:find-file`).
    Files,
    /// Open buffers (`<Space>b`, `:buffer-picker`).
    Buffers,
    /// Diagnostics across open documents (`<Space>d`).
    Diagnostics,
    /// Document symbols (`<Space>s`, `:symbols`).
    DocumentSymbols,
    /// Workspace symbols (`<Space>S`).
    WorkspaceSymbols,
    /// Ex commands (`<Space>:`).
    ExCommands,
    /// Jumplist entries (`<Space>j`).
    Jumplist,
    /// Recently opened files, most recent first (`<Space>o`, `:recent`).
    Recent,
    /// Live grep across workspace files (`<Space>g`, `:grep {pat}`).
    Grep(String),
    /// The undo tree of the focused document (`:undo`).
    UndoTree,
}

/// Work that an ex command asks the app to do, because it needs to send
/// keys or run more ex commands (`:normal`, `:g`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExRequest {
    /// Run `keys` as normal-mode keys, on each line of `lines` (or at the
    /// cursor).
    Normal {
        /// The lines, or `None` for the cursor position.
        lines: Option<(usize, usize)>,
        /// The keys, in key notation.
        keys: String,
    },
    /// Run `command` on each line in `Document::tracked`, as one undo step.
    Global {
        /// The ex command.
        command: String,
    },
    /// Run a shell command in the real terminal (`:!cmd`).
    Shell {
        /// The command.
        command: String,
    },
    /// Run a shell command in the background and show its output in a
    /// popup (`:sh cmd`).
    ShellPopup {
        /// The command, with `%` expanded.
        command: String,
    },
    /// Act on the language server of the current buffer.
    Lsp(LspAction),
    /// Format the current buffer with its language server, then save (and
    /// quit if `quit` is true).
    FormatAndSave {
        /// The target path, or `None` for the document's own path.
        path: Option<std::path::PathBuf>,
        /// True for `:wq` and `:x`.
        quit: bool,
    },
    /// Suspend the editor back to the parent shell (`<C-z>`, `:suspend`).
    Suspend,
}

/// The message when a command tries to change a buffer that is not
/// modifiable (`Document::modifiable`).
pub const NOT_MODIFIABLE: &str = "Buffer is not modifiable";

/// What `:lsp-log`, `:lsp-start`, `:lsp-restart`, `:lsp-stop` and
/// `:filetype` ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LspAction {
    /// Open the server's log file.
    Log,
    /// Start the server of the buffer, if none is running.
    Start,
    /// Stop the running server and start it again.
    Restart,
    /// Stop the server. It does not start again until `:lsp-start`.
    Stop,
    /// The language of the buffer changed (`:filetype`): close the buffer
    /// on its server, then open it on the server of the new language.
    Reattach,
}

/// All editor state.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of the editor state"
)]
pub struct Editor {
    /// The open documents.
    pub docs: BTreeMap<DocId, Document>,
    /// The views. Phase 1 has one.
    pub views: BTreeMap<ViewId, View>,
    /// The view that has the focus.
    pub focus: ViewId,
    /// The window layout.
    pub layout: Layout,
    /// The view that had the focus before, for `<C-w>p`.
    pub prev_focus: Option<ViewId>,
    /// The buffer that the focused window showed before, for `:e#` and
    /// `<C-^>`.
    pub alternate: Option<DocId>,
    /// The `:` command-line history, oldest first.
    pub cmd_history: Vec<String>,
    /// The `/` and `?` history, oldest first.
    pub search_history: Vec<String>,
    /// The area of all windows in the last frame (the screen without the
    /// command line).
    pub views_area: Rect,
    /// Center the focused view on its cursor at the next `prepare_frame`,
    /// when the window areas are known. A goto into a file that was just
    /// opened sets this: its view has no size before the next frame.
    pub center_pending: bool,
    /// The current mode.
    pub mode: Mode,
    /// The message on the last row, if any.
    pub message: Option<Message>,
    /// The command line, used in `Mode::Command`.
    pub cmdline: CmdLine,
    /// The configuration.
    pub config: Config,
    /// The current insert session, for the count of `3ihi<Esc>`.
    pub insert: Option<InsertSession>,
    /// The last `/` or `?` search.
    pub search: Option<SearchState>,
    /// True if search matches are highlighted. `:noh` clears it; the next
    /// search sets it.
    pub hlsearch: bool,
    /// The pattern of a search that is still being typed (incremental
    /// search). The UI highlights it instead of the last search.
    pub search_preview: Option<Pattern>,
    /// The jumplist: places before jumps, oldest first (`jumplist`).
    pub jumps: Vec<Jump>,
    /// The place in `jumps` for `<C-o>` and `<C-i>`. Equal to the length
    /// when no `<C-o>` is in progress.
    pub jump_index: usize,
    /// Where the last insert session ended, for `gi`.
    pub last_insert_pos: Option<usize>,
    /// The chars that replace mode overwrote, for `<BS>`. `None` for a char
    /// that replace mode added after the end of the line.
    pub replace_stack: Vec<Option<char>>,
    /// The pattern of `<C-n>`, for the next match.
    pub multi_pattern: Option<Pattern>,
    /// The last `:s`, for repeats.
    pub last_substitute: Option<SubstituteState>,
    /// The last replacement text, for `~` in a replacement.
    pub last_replacement: Option<String>,
    /// A `:s///c` that waits for answers.
    pub confirm: Option<ConfirmState>,
    /// Work for the app after an ex command.
    pub ex_requests: Vec<ExRequest>,
    /// A picker that a command asked the app to open.
    pub picker_request: Option<PickerRequest>,
    /// Requests for the language server, sent by the app after the event.
    pub lsp_requests: Vec<lsp_state::LspRequest>,
    /// Active LSP progress notification for the status line spinner.
    pub lsp_activity: LspActivity,
    /// Temporary inlay-hint visibility override (`<Space>i`). Flips
    /// `Options::inlay_hints` without changing the saved setting; `<Esc>`
    /// or `:set inlayhints` resets it.
    pub inlay_hints_override: bool,
    /// Planned `:s` edits previewed in place while typing in command-line mode.
    pub sub_preview: Vec<crate::core::changeset::Edit>,
    /// True when vibi started with no file and the start screen is visible.
    pub show_start_screen: bool,
    /// Recently opened files, most recent first: the start screen and
    /// the recent-files picker show them.
    pub recent_files: Vec<std::path::PathBuf>,
    /// The file that keeps `recent_files` after a restart. `None` in tests
    /// and in `--headless`: they do not read or write the user's list.
    /// `use_recent_store` sets it.
    pub recent_store: Option<std::path::PathBuf>,
    /// The directory of the recovery files (`recovery`). `None` turns
    /// crash recovery off: tests and `--headless`.
    pub recovery_dir: Option<std::path::PathBuf>,
    /// The argument list: the files of the command line or of the last
    /// `:args {file ...}`, for `:args`.
    pub arglist: Vec<std::path::PathBuf>,
    /// The quickfix list.
    pub quickfix: quickfix::Quickfix,
    /// True if `:!` can use the real terminal. False in tests and
    /// `--headless`: then `:!` captures the output.
    pub shell_interactive: bool,
    /// The registers for yank, delete and paste.
    pub registers: Registers,
    /// The register of the command that runs now (`"a` before it).
    pub register: Option<char>,
    /// The char argument of the command that runs now, for example the
    /// delimiter of `siw)`.
    pub op_char: Option<char>,
    /// The delimiters that the tag from the prompt replaces (`siwt`,
    /// `cs"t`). To add a tag, they are empty.
    pub surround_request: Option<Vec<Delimiters>>,
    /// The macro being recorded: the register, and the keys in notation.
    pub recording: Option<(char, String)>,
    /// Set when a motion or an operator fails. A macro stops then.
    pub failed: bool,
    /// The last `f t F T` search, for `;` and `,`.
    pub last_find: Option<CharSearch>,
    /// Set by `:q`. The event loop stops.
    pub should_quit: bool,
    last_id: u32,
    last_doc: u32,
}

impl Editor {
    /// An editor with one empty document in one view.
    pub fn new(config: Config) -> Self {
        crate::startup::mark("editor: creating");
        let mut editor = Self {
            docs: BTreeMap::new(),
            views: BTreeMap::new(),
            focus: ViewId(0),
            layout: Layout::Leaf(ViewId(0)),
            prev_focus: None,
            center_pending: false,
            alternate: None,
            cmd_history: Vec::new(),
            search_history: Vec::new(),
            views_area: Rect::default(),
            mode: Mode::Normal,
            message: None,
            cmdline: CmdLine::default(),
            config,
            insert: None,
            search: None,
            hlsearch: true,
            search_preview: None,
            jumps: Vec::new(),
            jump_index: 0,
            last_insert_pos: None,
            replace_stack: Vec::new(),
            multi_pattern: None,
            last_substitute: None,
            last_replacement: None,
            confirm: None,
            ex_requests: Vec::new(),
            picker_request: None,
            lsp_requests: Vec::new(),
            lsp_activity: LspActivity::default(),
            inlay_hints_override: false,
            sub_preview: Vec::new(),
            show_start_screen: false,
            recent_files: Vec::new(),
            recent_store: None,
            recovery_dir: None,
            arglist: Vec::new(),
            quickfix: quickfix::Quickfix::default(),
            shell_interactive: false,
            registers: Registers::default(),
            register: None,
            op_char: None,
            surround_request: None,
            recording: None,
            failed: false,
            last_find: None,
            should_quit: false,
            last_id: 0,
            last_doc: 0,
        };
        let doc = editor.new_scratch_doc();
        editor.focus = ViewId(editor.next_id());
        editor
            .views
            .insert(editor.focus, View::new(editor.focus, doc));
        editor.layout = Layout::Leaf(editor.focus);
        editor
    }

    /// The project root of the focused document: the directory that the
    /// file, grep and workspace symbol pickers search. See `root`.
    pub fn project_root(&self) -> std::path::PathBuf {
        self.root_of(self.current().1)
    }

    /// The project root of `doc`: its stored root, else the root that the
    /// walk finds for its path, or for the working directory without a
    /// path.
    pub fn root_of(&self, doc: &Document) -> std::path::PathBuf {
        doc.root
            .clone()
            .unwrap_or_else(|| root::project_root(doc.path.as_deref(), &root::working_dir()))
    }

    /// An editor with one document that holds `text`. For tests.
    pub fn with_text(config: Config, text: &str) -> Self {
        let mut editor = Self::new(config);
        let id = editor.current().1.id;
        editor.docs.insert(id, Document::from_str(id, text));
        editor
    }

    fn next_id(&mut self) -> u32 {
        self.last_id += 1;
        self.last_id
    }

    /// A new buffer number: 1, 2, 3 …, as vi shows them.
    fn next_doc_id(&mut self) -> DocId {
        self.last_doc += 1;
        DocId(self.last_doc)
    }

    /// The focused view and its document.
    ///
    /// # Panics
    ///
    /// Panics if the focused view or its document is missing. Each command
    /// keeps both, so this is a bug.
    pub fn current(&self) -> (&View, &Document) {
        let view = self
            .views
            .get(&self.focus)
            .expect("the focused view exists");
        (
            view,
            self.docs.get(&view.doc).expect("a view's document exists"),
        )
    }

    /// The focused view and its document, mutable.
    ///
    /// # Panics
    ///
    /// Panics if the focused view or its document is missing. Each command
    /// keeps both, so this is a bug.
    pub fn current_mut(&mut self) -> (&mut View, &mut Document) {
        let view = self
            .views
            .get_mut(&self.focus)
            .expect("the focused view exists");
        let doc = self
            .docs
            .get_mut(&view.doc)
            .expect("a view's document exists");
        (view, doc)
    }

    /// Apply sorted, non-overlapping `edits` to document `id`. The cursors
    /// of the focused view move with the text; the other views follow in
    /// `sync_views`. Return false if there is nothing to apply or the buffer
    /// is not modifiable.
    pub fn apply_edits(&mut self, id: DocId, edits: Vec<Edit>) -> bool {
        if edits.is_empty() || !self.docs.get(&id).is_some_and(|d| d.modifiable) {
            return false;
        }
        if self.current().1.id == id {
            let inserting = self.mode == Mode::Insert;
            let (view, doc) = self.current_mut();
            doc.apply_edits(edits, &mut view.cursors);
            if !inserting {
                view.cursors.clamp_normal(&doc.text);
            }
        } else if let Some(doc) = self.docs.get_mut(&id) {
            doc.apply_edits(edits, &mut Cursors::single(0));
        }
        true
    }

    /// Show an information message.
    pub fn set_info(&mut self, text: impl Into<String>) {
        self.message = Some(Message {
            text: text.into(),
            level: Level::Info,
        });
    }

    /// Show a warning on the message line, for example "search hit
    /// BOTTOM". It is red, but it does not get the error box.
    pub fn set_warning(&mut self, text: impl Into<String>) {
        self.message = Some(Message {
            text: text.into(),
            level: Level::Warn,
        });
    }

    /// Show an error message. The UI shows it in a box above the command
    /// line (`ui::error_box`).
    pub fn set_error(&mut self, text: impl Into<String>) {
        self.message = Some(Message {
            text: text.into(),
            level: Level::Error,
        });
    }

    /// `Document::open` with the options of the editor, and with
    /// `Document::recovery` set. If the file has recovered text, the message
    /// offers it.
    fn read_doc(&self, id: DocId, path: &std::path::Path) -> Result<(Document, String), String> {
        let (mut doc, message) = Document::open_with_editorconfig(
            id,
            path,
            &self.config.filetypes,
            self.config.options.editorconfig,
        )?;
        let message = recovery::offer(&mut doc, self.recovery_dir.as_deref(), message);
        Ok((doc, message))
    }

    /// Read the file at `path` into a new document and find its project
    /// root. The open does not change the working directory. Return the id
    /// and the message.
    fn add_doc(&mut self, path: &std::path::Path) -> Result<(DocId, String), String> {
        let id = self.next_doc_id();
        let (mut doc, message) = self.read_doc(id, path)?;
        doc.root = Some(self.root_of(&doc));
        self.docs.insert(id, doc);
        Ok((id, message))
    }

    /// The document for `path`: the open one, or a new one read from the
    /// file. It is not shown.
    ///
    /// # Errors
    ///
    /// Returns the message of `Document::open`.
    pub fn load_doc(&mut self, path: &std::path::Path) -> Result<DocId, String> {
        let open = self.docs.values().find(|d| {
            let own = d.path.as_deref();
            own.is_some_and(|own| arglist::same_file(own, path))
        });
        if let Some(doc) = open {
            return Ok(doc.id);
        }
        let (id, _) = self.add_doc(path)?;
        Ok(id)
    }

    /// True if inlay hints are currently visible (the configured option
    /// flipped by the temporary `<Space>i` override).
    pub fn inlay_hints_active(&self) -> bool {
        self.config.options.inlay_hints ^ self.inlay_hints_override
    }

    /// True if the current document has a language server.
    pub fn has_lsp(&self) -> bool {
        self.current().1.lsp.is_some()
    }

    /// Push `request` for the language server, or show a message if the
    /// buffer has no server.
    pub fn lsp_request(&mut self, request: lsp_state::LspRequest) {
        if self.has_lsp() {
            self.lsp_requests.push(request);
        } else {
            self.set_error("No language server for this buffer");
        }
    }

    /// Show the file at `path` in the focused view. A document that is
    /// already open for that path is reused; else the file is read into a
    /// new document. The old document stays loaded. Return the message.
    ///
    /// # Errors
    ///
    /// Returns the message of `Document::open`. Nothing changes then.
    pub fn open_path(&mut self, path: &std::path::Path) -> Result<String, String> {
        if let Some(id) = self
            .docs
            .values()
            .find(|d| {
                let own = d.path.as_deref();
                own.is_some_and(|own| arglist::same_file(own, path))
            })
            .map(|d| d.id)
        {
            self.show_doc(id);
            self.record_recent(path);
            return Ok(format!("\"{}\"", self.current().1.display_name()));
        }
        let (id, message) = self.add_doc(path)?;
        self.show_doc(id);
        self.show_start_screen = false;
        self.record_recent(path);
        Ok(message)
    }

    /// Open `path` as `open_path` does, and make its buffer not
    /// modifiable. `:lsp-log` uses it for the log of a language server.
    ///
    /// # Errors
    ///
    /// Returns the message of `open_path`.
    pub fn open_unmodifiable(&mut self, path: &std::path::Path) -> Result<String, String> {
        let message = self.open_path(path)?;
        self.current_mut().1.modifiable = false;
        Ok(message)
    }

    /// True if the text of the current buffer can change. Else show
    /// `NOT_MODIFIABLE`, set `failed` (a macro stops), and return false.
    pub fn check_modifiable(&mut self) -> bool {
        if self.current().1.modifiable {
            return true;
        }
        self.set_error(NOT_MODIFIABLE);
        self.failed = true;
        false
    }

    /// Load `recent_files` from `store`, and save each file that opens after
    /// this there.
    pub fn use_recent_store(&mut self, store: Option<std::path::PathBuf>) {
        self.recent_files = store.as_deref().map_or_else(Vec::new, recent::load);
        self.recent_store = store;
    }

    /// Put `path` first in `recent_files` and in the saved list.
    fn record_recent(&mut self, path: &std::path::Path) {
        recent::push_front(&mut self.recent_files, path);
        if let Some(store) = &self.recent_store {
            recent::record(store, path);
        }
    }

    /// Read the file of document `id` again, in place. Every view of it
    /// gets clamped cursors. The language is detected again; if it
    /// changed, `language_changed` runs. That acts on the current buffer,
    /// and `:e` reloads only the current buffer.
    ///
    /// # Errors
    ///
    /// Returns `E32` without a path, or the message of `Document::open`.
    pub fn reload(&mut self, id: DocId) -> Result<String, String> {
        let path = self
            .docs
            .get(&id)
            .and_then(|d| d.path.clone())
            .ok_or("E32: No file name")?;
        let (mut doc, message) = self.read_doc(id, &path)?;
        let old = self.docs.get_mut(&id);
        doc.last_visual = old.as_ref().and_then(|d| {
            let last = d.last_visual.as_ref()?;
            Some(last.reloaded(&d.text, &doc.text))
        });
        if let Some(old) = old.as_ref() {
            doc.marks = old.marks.reloaded(&old.text, &doc.text);
        }
        let changed = old.as_ref().map(|d| d.language()) != Some(doc.language());
        doc.root = old.as_ref().and_then(|d| d.root.clone());
        // A buffer that is not modifiable for a reason other than the
        // file permissions (the server log) stays so.
        if old.as_ref().is_some_and(|d| !d.modifiable && !d.read_only) {
            doc.modifiable = false;
        }
        doc.lsp = old.and_then(|d| d.lsp.take());
        doc.note_full_change();
        let len = doc.text.len_chars();
        self.docs.insert(id, doc);
        for view in self.views.values_mut().filter(|v| v.doc == id) {
            view.cursors =
                crate::core::cursor::Cursors::single(view.cursors.primary().pos.min(len));
        }
        if changed {
            self.language_changed();
        }
        Ok(message)
    }

    /// Show document `id` in the focused view, with the cursor at the start.
    ///
    /// # Panics
    ///
    /// Panics if the focused view is missing, which is a bug.
    pub fn show_doc(&mut self, id: DocId) {
        let focus = self.focus;
        let view = self.views.get_mut(&focus).expect("the focused view exists");
        if view.doc != id {
            self.alternate = Some(view.doc);
            *view = View::new(view.id, id);
        }
    }

    /// Remove buffer `id`. Each window that shows it shows the alternate
    /// buffer, another buffer, or a new empty buffer instead.
    pub fn delete_doc(&mut self, id: DocId) {
        self.docs.remove(&id);
        if self.alternate == Some(id) {
            self.alternate = None;
        }
        let fallback = match self.alternate.or_else(|| self.docs.keys().next().copied()) {
            Some(doc) => doc,
            None => self.new_scratch_doc(),
        };
        for view in self.views.values_mut().filter(|v| v.doc == id) {
            *view = View::new(view.id, fallback);
        }
        if self.alternate == Some(fallback) {
            self.alternate = None;
        }
    }

    /// A new help document with `text`, titled `title`, for the help file
    /// `path`. Help documents that no window shows are dropped first.
    /// Return its id.
    pub fn new_help_doc(&mut self, title: &str, path: &str, text: &str) -> DocId {
        let shown: Vec<DocId> = self.views.values().map(|v| v.doc).collect();
        self.docs
            .retain(|id, d| d.help.is_none() || shown.contains(id));
        let id = self.next_doc_id();
        let mut doc = Document::from_str(id, text);
        doc.help = Some(title.to_string());
        doc.help_path = Some(path.to_string());
        doc.modifiable = false;
        doc.set_language(Some("markdown"));
        self.docs.insert(id, doc);
        id
    }

    /// A new empty document. Return its id.
    pub fn new_scratch_doc(&mut self) -> DocId {
        let id = self.next_doc_id();
        self.docs.insert(id, Document::scratch(id));
        id
    }

    /// Split the focused window in `dir`. The new window shows `doc`, or the
    /// same document with the same cursors and scroll if `None`. The new
    /// window gets the focus.
    pub fn split(&mut self, dir: Dir, doc: Option<DocId>) -> ViewId {
        let id = ViewId(self.next_id());
        let current = self.current().0.clone();
        let view = match doc {
            Some(doc) if doc != current.doc => View::new(id, doc),
            _ => View { id, ..current },
        };
        self.views.insert(id, view);
        self.layout.split(self.focus, dir, id);
        self.set_focus(id);
        id
    }

    /// Give the focus to view `id`.
    pub fn set_focus(&mut self, id: ViewId) {
        if id != self.focus && self.views.contains_key(&id) {
            self.prev_focus = Some(self.focus);
            self.focus = id;
        }
    }

    /// Close the focused window. Return false if it is the last window
    /// (then nothing changes).
    pub fn close_focused(&mut self) -> bool {
        if self.views.len() < 2 {
            return false;
        }
        let order = self.layout.views();
        let index = order.iter().position(|v| *v == self.focus).unwrap_or(0);
        let closed = self.focus;
        self.layout.remove(closed);
        self.views.remove(&closed);
        let remaining = self.layout.views();
        let fallback = remaining[index.min(remaining.len() - 1)];
        self.focus = self
            .prev_focus
            .filter(|p| remaining.contains(p))
            .unwrap_or(fallback);
        self.prev_focus = None;
        true
    }

    /// Keep only the focused window.
    pub fn only(&mut self) {
        let focus = self.focus;
        self.views.retain(|id, _| *id == focus);
        self.layout = Layout::Leaf(focus);
        self.prev_focus = None;
    }

    /// Map the cursors of every view through the changes that other views
    /// made to its document since the last call. The focused view mapped
    /// its own cursors when it made the change. Map the jump list entries
    /// of the document too. Run this after each event.
    pub fn sync_views(&mut self) {
        let focus = self.focus;
        for doc in self.docs.values_mut() {
            let log = std::mem::take(&mut doc.change_log);
            if log.is_empty() {
                continue;
            }
            jumplist::map_jumps(&mut self.jumps, doc.id, &log);
            for view in self
                .views
                .values_mut()
                .filter(|v| v.doc == doc.id && v.id != focus)
            {
                for change in &log {
                    view.cursors.map_marks(change);
                }
            }
        }
    }

    /// Give the time `now` to the new revisions of each undo tree. The
    /// app calls this after each event, with its clock (fake in tests).
    pub fn stamp_history(&mut self, now: std::time::Instant) {
        for doc in self.docs.values_mut() {
            doc.history.stamp(now);
        }
    }

    /// True if any document has changes that are not saved.
    pub fn any_modified(&self) -> bool {
        self.docs.values().any(Document::is_modified)
    }

    /// Leave insert mode: end the history session and move each cursor
    /// one char left, as vi does.
    ///
    /// A command in the session (`<C-o>` and a picker) can show another
    /// document. Then the session of the first document also ends here,
    /// else its step stays open and takes all its later changes.
    pub fn exit_insert(&mut self) {
        self.last_insert_pos = Some(self.current().0.cursors.primary().pos);
        let focused = self.current().1.id;
        for doc in self.docs.values_mut().filter(|d| d.id != focused) {
            if doc.history.in_session() {
                doc.history.close();
            }
        }
        let (view, doc) = self.current_mut();
        doc.history.end_session(&view.cursors);
        for cursor in view.cursors.iter_mut() {
            let line_start = doc
                .text
                .line_to_char(doc.text.char_to_line(cursor.pos.min(doc.text.len_chars())));
            if cursor.pos > line_start {
                cursor.pos -= 1;
            }
            cursor.pos = crate::core::position::clamp_normal(&doc.text, cursor.pos);
            cursor.want_col = None;
        }
        self.mode = Mode::Normal;
    }

    /// Lay out the windows for a screen of `w` × `h` cells and scroll each
    /// view to its cursor. Run this before each frame.
    ///
    /// The last row is the command line. The windows share the rest.
    pub fn prepare_frame(&mut self, w: u16, h: u16) {
        self.views_area = Rect::new(0, 0, w, h).split_bottom(1).0;
        self.place_views();
        if std::mem::take(&mut self.center_pending) {
            self.center_focused();
        }
        self.update_sign_columns();
        let show_hints = self.inlay_hints_active();
        for view in self.views.values_mut() {
            if let Some(doc) = self.docs.get(&view.doc) {
                view.scroll_to_cursor(doc, &self.config.options, show_hints);
            }
        }
    }

    /// Give each view its area in the layout.
    fn place_views(&mut self) {
        for (id, area) in self.layout.areas(self.views_area) {
            if let Some(view) = self.views.get_mut(&id) {
                view.area = area;
            }
        }
    }

    /// Set `Document::sign_column` for each document: true if it has a
    /// file and a language server is configured for `Document::language`.
    /// A buffer with no file never gets a server.
    fn update_sign_columns(&mut self) {
        let lsp = &self.config.lsp;
        for doc in self.docs.values_mut() {
            doc.sign_column = doc.path.is_some() && doc.language().is_some_and(|l| lsp.handles(l));
        }
    }

    /// Scroll the focused view so that the cursor line is in the middle
    /// (`zz`).
    pub fn center_focused(&mut self) {
        let (view, doc) = self.current_mut();
        let pos = view.cursors.primary().pos.min(doc.text.len_chars());
        let line = doc.text.char_to_line(pos);
        let rows = usize::from(view.text_area().h);
        view.top_line = line.saturating_sub(rows.saturating_sub(1) / 2);
    }

    /// Give the focused view its area and scroll it to its cursor, as the
    /// next frame does. Keys that depend on the screen (`H`, `M`, `L`, `gj`,
    /// `<C-w>l`) run this first: several keys can run before a frame, and
    /// the key before can change the layout or the cursor.
    pub fn scroll_focused(&mut self) {
        self.place_views();
        let show_hints = self.inlay_hints_active();
        if let Some(view) = self.views.get_mut(&self.focus)
            && let Some(doc) = self.docs.get(&view.doc)
        {
            view.scroll_to_cursor(doc, &self.config.options, show_hints);
        }
    }

    /// The pattern whose matches the screen shows: the search that is still
    /// being typed, or the last search while `hlsearch` is on.
    pub fn shown_search(&self) -> Option<&Pattern> {
        let last = self.search.as_ref().filter(|_| self.hlsearch);
        self.search_preview.as_ref().or(last.map(|s| &s.pattern))
    }

    /// Line `line` of `doc` as the screen shows it, with the inlay hints if
    /// they are visible now.
    pub fn visual_line<'a>(&self, doc: &'a Document, line: usize) -> VisualLine<'a> {
        doc.visual_line(line, &self.config.options, self.inlay_hints_active())
    }

    /// Effective tab width for `doc`: `.editorconfig`, buffer-local override,
    /// per-language default, then `Options::tab_width`.
    pub fn doc_tab_width(&self, doc: &Document) -> usize {
        doc.effective_tab_width(&self.config.options)
    }

    /// Effective `expand_tab` for `doc`: `.editorconfig`, buffer-local
    /// override, per-language default, then `Options::expand_tab`.
    pub fn doc_expand_tab(&self, doc: &Document) -> bool {
        doc.effective_expand_tab(&self.config.options)
    }
}
