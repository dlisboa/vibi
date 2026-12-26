//! A document: the text of one file (or of a new buffer) and its history.
//!
//! `Document::apply` is the only function that changes the text. It
//! applies a changeset, records it in the history and maps the cursors.
//!
//! `open` reads a file and `save` writes it. `docs/walkthroughs/save-to-disk.md`
//! follows a save step by step. A save is atomic: vibi writes a temporary
//! file next to the target, calls `fsync`, and renames it over the target.
//! A crash during a save never leaves a half-written file.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ropey::Rope;

use crate::config::filetypes::Filetypes;
use crate::config::options::Options;
use crate::core::change::Change;
use crate::core::changeset::{Assoc, ChangeSet, Edit, new_starts};
use crate::core::cursor::Cursors;
use crate::core::editorconfig::{self as core_ec, Charset, EditorConfig};
use crate::core::history::History;
use crate::core::indent::{self, DetectedIndent};
use crate::core::line_ending::{self, LineEnding};
use crate::editor::editorconfig;
use crate::editor::git::{self, DiffKind};
use crate::editor::inlay::VisualLine;
use crate::editor::language;
use crate::editor::last_visual::LastVisual;
use crate::editor::lsp_state::{Diagnostic, DocLsp, InlayHint, LspChange};
use crate::editor::marks::Marks;
use crate::editor::recovery::Recovery;
use crate::syntax::Syntax;

/// A unique id for a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocId(pub u32);

/// Buffer-local indentation overrides, populated by auto-detection on open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IndentConfig {
    /// Spaces per indent level, or `None` to inherit `Options::tab_width`.
    pub tab_width: Option<usize>,
    /// Insert spaces for `<Tab>`, or `None` to inherit `Options::expand_tab`.
    pub expand_tab: Option<bool>,
}

/// The text of one buffer, with its file and its undo history.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of the document"
)]
pub struct Document {
    /// The id.
    pub id: DocId,
    /// The text, always with LF line endings.
    pub text: Rope,
    /// The file, or `None` for a new buffer.
    pub path: Option<PathBuf>,
    /// The project root of the file (`editor::root`). The editor finds it
    /// once, when it opens the file or when a save gives the buffer its
    /// path. `None` for a buffer with no path.
    pub root: Option<PathBuf>,
    /// The undo history.
    pub history: History,
    /// The line ending of the file on disk.
    pub line_ending: LineEnding,
    /// True if the file ended with a line break when it was read. A new
    /// buffer counts as true, so a save adds the final line break.
    pub had_final_newline: bool,
    /// The modification time of the file at the last read or save.
    pub mtime: Option<SystemTime>,
    /// The marks of this document. Every edit maps them.
    pub marks: Marks,
    /// The last visual selection, for `gv`. Every edit maps it.
    pub last_visual: Option<LastVisual>,
    /// Positions that commands follow through edits, for example the lines
    /// that `:g` marks. Every edit maps them, as it maps the marks.
    pub tracked: Vec<usize>,
    /// The changes since the last `Editor::sync_views`. The editor maps the
    /// jump list and the cursors of the other views of this document
    /// through them.
    pub change_log: Vec<Change>,
    /// How many edits ran, also those that did not change the text. `.`
    /// uses it to know that a command was an edit (`app::repeat`).
    pub edits_run: usize,
    /// The diagnostics of the language server. Every edit maps them.
    pub diagnostics: Vec<Diagnostic>,
    /// The inline LSP inlay hints of the document, sorted by `pos`.
    pub inlay_hints: Vec<InlayHint>,
    /// The sync state, while a language server has the document open.
    pub lsp: Option<DocLsp>,
    /// Keep the sign column of the gutter, even without a diagnostic. True
    /// if a language server is configured for the language of the file
    /// (`Editor::prepare_frame`). Then the text does not move when the
    /// server starts, or when the first diagnostic comes.
    pub sign_column: bool,
    /// The syntax tree, for a language with a grammar (`crate::syntax`).
    pub syntax: Option<Syntax>,
    /// The language id (`language()`). Only `set_language` changes it.
    language: Option<&'static str>,
    /// Buffer-local indentation overrides detected from the file.
    pub indent: IndentConfig,
    /// For a help document (`:help`): its title. A help document is never
    /// modified, so `:q` closes it without a warning.
    pub help: Option<String>,
    /// For a help document: the path of its help file in `help/`. A jump
    /// list entry keeps it, to show the page again (`editor::jumplist`).
    pub help_path: Option<String>,
    /// True if the user cannot write the file. `open` finds it once.
    pub read_only: bool,
    /// False if commands must not change the text: for a help page, a
    /// read-only file and the log of a language server. Then no command
    /// enters insert or replace mode (`Editor::refuse_edit`).
    pub modifiable: bool,
    /// Resolved `.editorconfig` properties for this document.
    pub editorconfig: EditorConfig,
    /// Cached git branch name read from `.git/HEAD`.
    pub git_branch: Option<String>,
    /// Cached git diff marks per 0-based line, refreshed on save.
    pub diff_marks: BTreeMap<usize, DiffKind>,
    /// The text of this file from a crash, if there is one (`recovery`).
    pub recovery: Option<Recovery>,
    saved_revision: usize,
    save_count: u64,
}

impl Document {
    /// An empty document with no file.
    pub fn scratch(id: DocId) -> Self {
        Self::from_str(id, "")
    }

    /// A document with `text` and no file. CRLF line endings are converted
    /// to LF, and the document remembers them for a save.
    pub fn from_str(id: DocId, text: &str) -> Self {
        let line_ending = line_ending::detect(text);
        let text = line_ending::normalize_to_lf(text.to_string());
        Self {
            id,
            had_final_newline: text.is_empty() || text.ends_with('\n'),
            text: Rope::from_str(&text),
            path: None,
            root: None,
            history: History::default(),
            line_ending,
            mtime: None,
            marks: Marks::default(),
            last_visual: None,
            tracked: Vec::new(),
            change_log: Vec::new(),
            edits_run: 0,
            diagnostics: Vec::new(),
            inlay_hints: Vec::new(),
            lsp: None,
            sign_column: false,
            help: None,
            help_path: None,
            read_only: false,
            modifiable: true,
            editorconfig: EditorConfig::default(),
            git_branch: None,
            diff_marks: BTreeMap::new(),
            syntax: None,
            language: None,
            indent: IndentConfig::default(),
            recovery: None,
            saved_revision: 0,
            save_count: 0,
        }
    }

    /// Apply `cs` to the text, record it in the history and map `cursors`
    /// through it. If no history step is open, the change is its own step.
    pub fn apply(&mut self, cs: ChangeSet, cursors: &mut Cursors) {
        self.apply_change(Change::new(cs, &self.text), cursors);
    }

    /// Apply `change`, as `apply` does.
    ///
    /// A change without an insert or a delete makes no undo step, so the
    /// next `u` undoes a change that you can see.
    pub fn apply_change(&mut self, change: Change, cursors: &mut Cursors) {
        self.edits_run += 1;
        if change.set().first_change().is_none() {
            return;
        }
        let own_step = !self.history.is_open();
        if own_step {
            self.history.begin_step(cursors);
        }
        self.note_places();
        let cs = change.set();
        let inverse = cs.invert(&self.text);
        if let Some(lsp) = &mut self.lsp {
            lsp.changes
                .push(LspChange::Edit(cs.clone(), self.text.clone()));
        }
        let old = self.syntax.is_some().then(|| self.text.clone());
        cs.apply(&mut self.text);
        if let (Some(syntax), Some(old)) = (&mut self.syntax, old) {
            syntax.update(cs, &old, &self.text);
        }
        cursors.map(cs);
        self.map_positions(&change);
        if let Some(first) = cs.first_change() {
            self.marks.set('.', cs.map_pos(first, Assoc::Before));
        }
        self.change_log.push(change.clone());
        self.history.record(change.into_set(), inverse);
        if own_step {
            self.history.end_step(cursors);
        }
    }

    /// Apply `edits` as one change, as `apply` does. The edits must be
    /// sorted and must not overlap (`ChangeSet::from_edits`). An edit that
    /// puts the same text again is left out: if all are so, there is no undo
    /// step.
    ///
    /// Return where each edit starts in the new text. Edits that touch keep
    /// a start of their own (`changeset::new_starts`).
    pub fn apply_edits(
        &mut self,
        edits: impl IntoIterator<Item = Edit>,
        cursors: &mut Cursors,
    ) -> Vec<usize> {
        let mut edits: Vec<Edit> = edits.into_iter().collect();
        let starts = new_starts(&edits);
        edits.retain(|edit| edit.changes(&self.text));
        self.apply(ChangeSet::from_edits(self.text.len_chars(), edits), cursors);
        starts
    }

    /// Note the marks and the last selection at the current revision,
    /// before the text changes (`editor::noted`).
    fn note_places(&mut self) {
        self.marks.note(&self.history);
        if let Some(last) = &mut self.last_visual {
            last.note(&self.history);
        }
    }

    /// Map the marks, the last selection, the tracked positions, the
    /// diagnostics and the inlay hints through `change`.
    fn map_positions(&mut self, change: &Change) {
        self.marks.map(change);
        for pos in &mut self.tracked {
            *pos = change.map_mark(*pos);
        }
        if let Some(last) = &mut self.last_visual {
            last.map(change);
        }
        let cs = change.set();
        for diag in &mut self.diagnostics {
            let start = cs.map_pos(diag.range.0, Assoc::After);
            let end = cs.map_pos(diag.range.1, Assoc::Before).max(start);
            diag.range = (start, end);
        }
        for hint in &mut self.inlay_hints {
            hint.pos = cs.map_pos(hint.pos, Assoc::After);
        }
    }

    /// Tell the language server to take the whole text at the next sync.
    /// Undo and redo use this: their changesets have no old text.
    pub fn note_full_change(&mut self) {
        if let Some(lsp) = &mut self.lsp {
            lsp.changes.push(LspChange::Full);
        }
        if let Some(syntax) = &mut self.syntax {
            syntax.reparse(&self.text);
        }
    }

    /// Forget the language server and what it sent: the diagnostics and the
    /// inlay hints.
    pub fn detach_server(&mut self) {
        self.lsp = None;
        self.diagnostics.clear();
        self.inlay_hints.clear();
    }

    /// The most severe diagnostic that starts on `line`.
    pub fn worst_diagnostic(&self, line: usize) -> Option<&Diagnostic> {
        let len = self.text.len_chars();
        self.diagnostics
            .iter()
            .filter(|d| self.text.char_to_line(d.range.0.min(len)) == line)
            .min_by_key(|d| d.severity)
    }

    /// The version of the text that the language server has. `None` if no
    /// server has the document.
    pub fn lsp_version(&self) -> Option<i64> {
        self.lsp.as_ref().map(|l| l.version)
    }

    /// The language id of the document (an LSP language id), or `None`.
    /// The statusline, the sign column, the LSP, the syntax tree, the indent
    /// rules and the comment commands all use this id. It does not read the
    /// path: `:filetype` can override the language of one buffer.
    pub fn language(&self) -> Option<&'static str> {
        self.language
    }

    /// Store `language` (an LSP language id) and parse the text with its
    /// grammar. Return false if the language has a grammar but the text
    /// is too large for it.
    pub fn set_language(&mut self, language: Option<&'static str>) -> bool {
        self.language = language;
        self.syntax = language.and_then(|l| Syntax::parse(&self.text, l));
        let has_grammar = language
            .and_then(crate::syntax::languages::for_id)
            .is_some();
        self.syntax.is_some() || !has_grammar
    }

    /// The `.editorconfig` properties. None is set if `enabled` (the option
    /// `editorconfig`) is false.
    fn active_editorconfig(&self, enabled: bool) -> EditorConfig {
        if enabled {
            self.editorconfig.clone()
        } else {
            EditorConfig::default()
        }
    }

    /// Effective tab width for this document: `.editorconfig`,
    /// buffer-local override (`:set` or detected), per-language default,
    /// then `options.tab_width`.
    pub fn effective_tab_width(&self, options: &Options) -> usize {
        let fallback = self
            .indent
            .tab_width
            .unwrap_or_else(|| options.tab_width_for(self.language()));
        self.active_editorconfig(options.editorconfig)
            .effective_tab_width(fallback)
    }

    /// Line `line` as the screen shows it, with the inlay hints if
    /// `show_hints` is true (`Editor::inlay_hints_active`).
    pub fn visual_line(&self, line: usize, options: &Options, show_hints: bool) -> VisualLine<'_> {
        let hints = if show_hints {
            self.inlay_hints.as_slice()
        } else {
            &[]
        };
        VisualLine::new(&self.text, line, hints, self.effective_tab_width(options))
    }

    /// Effective indent width for this document (`indent_size` when set in
    /// `.editorconfig`, else [`Document::effective_tab_width`]).
    pub fn effective_indent_width(&self, options: &Options) -> usize {
        self.effective_indent_width_for(options, self.language())
    }

    /// `effective_indent_width` for text of `language` inside the document.
    pub fn effective_indent_width_for(&self, options: &Options, language: Option<&str>) -> usize {
        let fallback = self
            .indent
            .tab_width
            .unwrap_or_else(|| options.tab_width_for(language));
        self.active_editorconfig(options.editorconfig)
            .effective_indent_size(fallback)
    }

    /// Effective `expand_tab` for this document: `.editorconfig`,
    /// buffer-local override (`:set` or detected), per-language default,
    /// then `options.expand_tab`.
    pub fn effective_expand_tab(&self, options: &Options) -> bool {
        self.effective_expand_tab_for(options, self.language())
    }

    /// `effective_expand_tab` for text of `language` inside the document.
    pub fn effective_expand_tab_for(&self, options: &Options, language: Option<&str>) -> bool {
        let fallback = self
            .indent
            .expand_tab
            .unwrap_or_else(|| options.expand_tab_for(language));
        self.active_editorconfig(options.editorconfig)
            .effective_expand_tab(fallback)
    }

    /// True if char position `pos` sits inside a parsed string literal.
    pub fn is_in_string(&self, pos: usize) -> bool {
        self.syntax
            .as_ref()
            .is_some_and(|s| s.is_in_string(&self.text, pos))
    }

    /// Undo one step. Return the cursors from before it.
    pub fn undo(&mut self) -> Option<Cursors> {
        self.travel(History::undo)
    }

    /// Redo one step. Return the cursors from after it.
    pub fn redo(&mut self) -> Option<Cursors> {
        self.travel(History::redo)
    }

    /// Go to revision `id` of the undo tree. Return the cursors of the
    /// last step on the path.
    pub fn jump_to_revision(&mut self, id: usize) -> Option<Cursors> {
        self.travel(|history, text| history.jump(id, text))
    }

    /// `g-` (`later` false) or `g+`: go `count` revisions back or forward
    /// in time.
    pub fn time_travel(&mut self, count: usize, later: bool) -> Option<Cursors> {
        if later {
            self.travel(|history, text| history.later(count, text))
        } else {
            self.travel(|history, text| history.earlier(count, text))
        }
    }

    /// Move in the history with `go`, then map the marks and the other
    /// positions through the applied changesets.
    fn travel(
        &mut self,
        go: impl FnOnce(&mut History, &mut Rope) -> Option<(Cursors, Vec<ChangeSet>)>,
    ) -> Option<Cursors> {
        self.note_places();
        let mut old = self.text.clone();
        let (cursors, applied) = go(&mut self.history, &mut self.text)?;
        for cs in applied {
            let change = Change::new(cs, &old);
            change.set().apply(&mut old);
            self.map_positions(&change);
            self.change_log.push(change);
        }
        self.marks.restore(&self.history);
        if let Some(last) = &mut self.last_visual {
            last.restore(&self.history);
        }
        self.note_full_change();
        Some(cursors)
    }

    /// The history revision at the last save (or load).
    pub fn saved_revision(&self) -> usize {
        self.saved_revision
    }

    /// How many times this document has been saved.
    pub fn save_count(&self) -> u64 {
        self.save_count
    }

    /// True if the text differs from the last save (or from the load).
    pub fn is_modified(&self) -> bool {
        self.help.is_none() && self.history.revision() != self.saved_revision
    }

    /// True if a crash now would lose text. `is_modified` is false until
    /// the first insert session ends; this also sees its open changes.
    pub fn has_unsaved_text(&self) -> bool {
        self.is_modified() || (self.help.is_none() && self.history.has_open_changes())
    }

    /// Mark the current text as saved.
    pub fn mark_saved(&mut self) {
        self.saved_revision = self.history.revision();
    }

    /// Effective line ending written on save and shown in the status line.
    pub fn effective_line_ending(&self, use_editorconfig: bool) -> LineEnding {
        self.active_editorconfig(use_editorconfig)
            .end_of_line
            .unwrap_or(self.line_ending)
    }

    /// Effective charset declared by `.editorconfig`, if enabled.
    pub fn effective_charset(&self, use_editorconfig: bool) -> Option<Charset> {
        self.active_editorconfig(use_editorconfig).charset
    }

    /// Reload `.editorconfig` properties from the document's path.
    pub fn load_editorconfig(&mut self) {
        self.editorconfig = self
            .path
            .as_deref()
            .map_or_else(EditorConfig::default, editorconfig::load);
    }

    /// Read the file at `path`. Return the document and the message for the
    /// user. A missing file gives an empty document with that path. The
    /// language comes from `language::detect`: a rule of `rules` first,
    /// then the built-in detection.
    ///
    /// # Errors
    ///
    /// Returns a message if the path is a directory, cannot be read, or is
    /// not valid UTF-8.
    pub fn open(id: DocId, path: &Path, rules: &Filetypes) -> Result<(Document, String), String> {
        Self::open_with_editorconfig(id, path, rules, true)
    }

    /// As [`Document::open`], controlling whether `.editorconfig` is loaded.
    ///
    /// # Errors
    ///
    /// Returns a message if the path is a directory, cannot be read, or is
    /// not valid UTF-8.
    pub fn open_with_editorconfig(
        id: DocId,
        path: &Path,
        rules: &Filetypes,
        use_editorconfig: bool,
    ) -> Result<(Document, String), String> {
        let shown = path.display();
        if path.is_dir() {
            return Err(format!("\"{shown}\" is a directory"));
        }
        let ec = if use_editorconfig {
            editorconfig::load(path)
        } else {
            EditorConfig::default()
        };
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(open_new_doc(id, path, rules, ec));
            }
            Err(e) => return Err(format!("\"{shown}\" {e}")),
        };
        crate::startup::mark_with(|| format!("file: read {shown}"));
        let text =
            String::from_utf8(bytes).map_err(|_| format!("\"{shown}\" is not valid UTF-8"))?;
        Ok(finish_open_doc(id, path, rules, &text, ec))
    }

    /// The LSP language id using `path` if given, else the document's language.
    pub fn language_for_path(&self, path: Option<&Path>) -> Option<&str> {
        if path.is_none() || path == self.path.as_deref() {
            return self.language();
        }
        let path = path?;
        let first = self
            .text
            .lines()
            .next()
            .map_or_else(String::new, |l| l.to_string());
        crate::editor::language::language_for(path, &first)
    }

    /// Validate that saving to `path` (or the document's own path) is
    /// allowed, and return the target path.
    ///
    /// # Errors
    ///
    /// Returns `E32` if there is no path, or a warning if the file changed
    /// on disk and `force` is false.
    pub fn check_save(&self, path: Option<&Path>, force: bool) -> Result<PathBuf, String> {
        let target = path
            .map(Path::to_path_buf)
            .or_else(|| self.path.clone())
            .ok_or("E32: No file name")?;
        let own_file = self.path.as_deref() == Some(target.as_path());
        if own_file && !force && self.changed_on_disk(&target) {
            return Err(
                "WARNING: The file has been changed since reading it!!! (add ! to override)"
                    .to_string(),
            );
        }
        Ok(target)
    }

    /// Write the text to `path`, or to the document's own path. `force`
    /// skips the check for a change on disk. Return the message for the
    /// user. A buffer with no path takes `path` as its path.
    ///
    /// # Errors
    ///
    /// Returns a message if there is no path, the file changed on disk
    /// since the last read (without `force`), or the write fails. The
    /// buffer does not change on an error.
    pub fn save(&mut self, path: Option<&Path>, force: bool) -> Result<String, String> {
        self.save_with_options(path, force, true, None)
    }

    /// As [`Document::save`], with explicit `.editorconfig` toggle and
    /// optional focused view cursors to map through trailing-whitespace trim.
    ///
    /// # Errors
    ///
    /// Returns a message if there is no path, the file changed on disk
    /// since the last read (without `force`), or the write fails. The
    /// buffer does not change on an error.
    pub fn save_with_options(
        &mut self,
        path: Option<&Path>,
        force: bool,
        use_editorconfig: bool,
        cursors: Option<&mut Cursors>,
    ) -> Result<String, String> {
        let target = self.check_save(path, force)?;
        let own_file = self.is_own_file(&target);
        let ec = if use_editorconfig && !own_file {
            editorconfig::load(&target)
        } else {
            self.active_editorconfig(use_editorconfig)
        };
        let le = ec.end_of_line.unwrap_or(self.line_ending);
        let content = self.disk_text_with(&ec);
        write_atomic(&target, content.as_bytes()).map_err(|e| {
            format!(
                "\"{}\" E212: Can't open file for writing: {e}",
                target.display()
            )
        })?;
        self.finish_save(&target, &ec, use_editorconfig, cursors);
        let name = target
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        Ok(format!("\"{name}\" {} written", count_label(&content, le)))
    }

    fn finish_save(
        &mut self,
        target: &Path,
        ec: &EditorConfig,
        use_editorconfig: bool,
        cursors: Option<&mut Cursors>,
    ) {
        if self.path.is_none() {
            self.root = Some(crate::editor::root::project_root(
                Some(target),
                &crate::editor::root::working_dir(),
            ));
            self.path = Some(target.to_path_buf());
            if use_editorconfig {
                self.editorconfig = ec.clone();
            }
        }
        if self.is_own_file(target) {
            if ec.trim_trailing_whitespace == Some(true) {
                self.trim_trailing_in_place(cursors);
            }
            self.mark_saved();
            self.save_count += 1;
            if let Some(recovery) = self.recovery.take_if(|r| r.loaded) {
                let _ = fs::remove_file(recovery.file);
            }
            if let Some(lsp) = &mut self.lsp {
                lsp.saved = true;
            }
            self.mtime = modified_time(target);
            self.refresh_git_branch();
            self.refresh_diff();
        }
    }

    /// True if `path` names the file of this buffer, relative or not.
    fn is_own_file(&self, path: &Path) -> bool {
        let own = self.path.as_deref();
        own.is_some_and(|own| super::arglist::same_file(own, path))
    }

    fn trim_trailing_in_place(&mut self, cursors: Option<&mut Cursors>) {
        let edits = core_ec::trim_trailing_edits(&self.text);
        if edits.is_empty() {
            return;
        }
        if let Some(cursors) = cursors {
            self.apply_edits(edits, cursors);
            cursors.clamp_normal(&self.text);
        } else {
            self.apply_edits(edits, &mut Cursors::single(0));
        }
    }

    /// True if the file at `path` is newer than the last read or save.
    fn changed_on_disk(&self, path: &Path) -> bool {
        match (self.mtime, modified_time(path)) {
            (Some(known), Some(now)) => now > known,
            _ => false,
        }
    }

    /// The text as it goes to disk: with whitespace trimming, the final
    /// line break rule, the line ending and optional UTF-8 BOM.
    fn disk_text_with(&self, ec: &EditorConfig) -> String {
        let mut text = String::with_capacity(self.text.len_bytes() + 1);
        for chunk in self.text.chunks() {
            text.push_str(chunk);
        }
        if ec.trim_trailing_whitespace == Some(true) {
            text = core_ec::trim_trailing_whitespace(&text);
        }
        let want_final = ec.insert_final_newline.unwrap_or(self.had_final_newline);
        if want_final {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
        } else if ec.insert_final_newline == Some(false) && text.ends_with('\n') {
            text.pop();
        }
        let le = ec.end_of_line.unwrap_or(self.line_ending);
        let mut out = line_ending::apply(le, &text);
        if ec.charset == Some(Charset::Utf8Bom) && !out.starts_with('\u{feff}') {
            out.insert(0, '\u{feff}');
        }
        out
    }

    /// Refresh the cached git branch name from `.git/HEAD`.
    pub fn refresh_git_branch(&mut self) {
        self.git_branch = self.path.as_deref().and_then(git::read_branch);
    }

    /// Refresh the cached git diff marks by running `git diff`.
    pub fn refresh_diff(&mut self) {
        self.diff_marks = self
            .path
            .as_deref()
            .map_or_else(BTreeMap::new, git::diff_lines);
    }

    /// The file name for the status line, or `[No Name]`.
    pub fn display_name(&self) -> String {
        if let Some(title) = &self.help {
            return format!("[help] {title}");
        }
        self.path.as_ref().and_then(|p| p.file_name()).map_or_else(
            || "[No Name]".to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    }
}

/// Detect buffer-local indentation overrides from `text`.
fn detected_indent_config(text: &Rope) -> IndentConfig {
    match indent::detect_indent(text) {
        Some(DetectedIndent::Tabs) => IndentConfig {
            tab_width: None,
            expand_tab: Some(false),
        },
        Some(DetectedIndent::Spaces(w)) => IndentConfig {
            tab_width: Some(w),
            expand_tab: Some(true),
        },
        None => IndentConfig::default(),
    }
}

/// Build a new (not yet on disk) document with resolved `.editorconfig`.
fn open_new_doc(id: DocId, path: &Path, rules: &Filetypes, ec: EditorConfig) -> (Document, String) {
    let mut doc = Document::scratch(id);
    doc.path = Some(path.to_path_buf());
    doc.set_language(language::detect(rules, path, ""));
    doc.editorconfig = ec;
    let charset_note = charset_warning(&doc.editorconfig);
    let message = format!("\"{}\" [New]{charset_note}", doc.display_name());
    (doc, message)
}

/// A document with the text `raw` of a file. If `ec` declares a UTF-8
/// charset, a byte order mark is not part of the text. If `ec` declares
/// `end_of_line = cr` and the text has CR and no LF, each CR is a line
/// break.
fn doc_from_file_text(id: DocId, raw: &str, ec: &EditorConfig) -> Document {
    let mut text = raw;
    if ec.charset.is_some_and(Charset::is_utf8) {
        text = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    }
    let cr_breaks =
        ec.end_of_line == Some(LineEnding::Cr) && !text.contains('\n') && text.contains('\r');
    if !cr_breaks {
        return Document::from_str(id, text);
    }
    let normalized = line_ending::normalize_cr_to_lf(text.to_string());
    let mut doc = Document::from_str(id, &normalized);
    doc.line_ending = LineEnding::Cr;
    doc
}

/// Populate a loaded document from UTF-8 file text and `.editorconfig`.
fn finish_open_doc(
    id: DocId,
    path: &Path,
    rules: &Filetypes,
    raw: &str,
    ec: EditorConfig,
) -> (Document, String) {
    let mut doc = doc_from_file_text(id, raw, &ec);
    doc.path = Some(path.to_path_buf());
    doc.mtime = modified_time(path);
    doc.read_only = !writable(path);
    doc.modifiable = !doc.read_only;
    doc.indent = detected_indent_config(&doc.text);
    doc.editorconfig = ec;
    doc.refresh_git_branch();
    crate::startup::mark("file: git branch read");
    let first_line = doc.text.line(0).to_string();
    let language = language::detect(rules, path, first_line.trim_end_matches('\n'));
    let size_note = if doc.set_language(language) {
        ""
    } else {
        " (too large for syntax colors)"
    };
    let message = format!(
        "\"{}\" {}{size_note}{}",
        doc.display_name(),
        count_label(raw, doc.line_ending),
        charset_warning(&doc.editorconfig)
    );
    (doc, message)
}

/// Warning suffix when `.editorconfig` asks for a non-UTF-8 charset.
fn charset_warning(ec: &EditorConfig) -> String {
    match ec.charset {
        Some(c) if !c.is_utf8() => {
            format!(
                " (editorconfig charset={} unsupported; using UTF-8)",
                c.as_str()
            )
        }
        _ => String::new(),
    }
}

/// `"3L, 42B"`: the number of lines and bytes of `text`, as vi shows them.
fn count_label(text: &str, le: LineEnding) -> String {
    let sep = if le == LineEnding::Cr { '\r' } else { '\n' };
    let lines = text.matches(sep).count() + usize::from(!text.is_empty() && !text.ends_with(sep));
    format!("{lines}L, {}B", text.len())
}

/// True if the user can write the file at `path`. Open it for writing,
/// without create and without truncate: this changes nothing on disk. The
/// mode bits alone do not tell it: they depend on the owner, and a file on
/// a read-only volume has write bits too. The caller has read the file,
/// so each error means that the user cannot write it.
fn writable(path: &Path) -> bool {
    fs::OpenOptions::new().write(true).open(path).is_ok()
}

fn modified_time(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Write `bytes` to `path` atomically: write `path.vibi-tmp` in the same
/// directory, `fsync` it, copy the permissions of the old file, then
/// rename it over `path`. On an error, remove the temporary file.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut tmp_name = path.as_os_str().to_owned();
    tmp_name.push(".vibi-tmp");
    let tmp = PathBuf::from(tmp_name);
    let result = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        if let Ok(meta) = fs::metadata(path) {
            fs::set_permissions(&tmp, meta.permissions())?;
        }
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_records_and_marks_modified() {
        let mut doc = Document::from_str(DocId(1), "ab\n");
        let mut cursors = Cursors::single(1);
        assert!(!doc.is_modified());
        doc.apply(ChangeSet::insert(3, 0, "x"), &mut cursors);
        assert_eq!(doc.text, "xab\n");
        assert_eq!(cursors.primary().pos, 2);
        assert!(doc.is_modified());
        doc.mark_saved();
        assert!(!doc.is_modified());
    }

    #[test]
    fn edits_apply_as_one_step() {
        let mut doc = Document::from_str(DocId(1), "abc\n");
        let mut cursors = Cursors::single(2);
        doc.apply_edits([Edit::insert(0, "x"), Edit::delete(1..2)], &mut cursors);
        assert_eq!(doc.text, "xac\n");
        assert_eq!(cursors.primary().pos, 2);
        doc.undo();
        assert_eq!(doc.text, "abc\n");
    }

    #[test]
    fn an_edit_that_puts_the_same_text_makes_no_step() {
        let mut doc = Document::from_str(DocId(1), "abc\n");
        let mut cursors = Cursors::single(2);
        let same = || [Edit::replace(0..1, "a"), Edit::delete(1..1)];
        assert_eq!(doc.apply_edits(same(), &mut cursors), [0, 1]);
        assert!(!doc.is_modified());
        let one = [Edit::replace(0..1, "xy"), Edit::replace(1..2, "b")];
        assert_eq!(doc.apply_edits(one, &mut cursors), [0, 2]);
        assert_eq!(doc.text, "xybc\n");
        doc.undo();
        assert_eq!(
            (doc.text.to_string().as_str(), doc.is_modified()),
            ("abc\n", false)
        );
        assert_eq!(doc.edits_run, 2);
    }

    #[test]
    fn crlf_is_converted_and_remembered() {
        let doc = Document::from_str(DocId(1), "a\r\nb\r\n");
        assert_eq!(doc.text, "a\nb\n");
        assert_eq!(doc.line_ending, LineEnding::Crlf);
        assert!(doc.had_final_newline);
        assert!(!Document::from_str(DocId(1), "a").had_final_newline);
    }

    #[test]
    fn display_name() {
        let mut doc = Document::scratch(DocId(1));
        assert_eq!(doc.display_name(), "[No Name]");
        doc.path = Some(PathBuf::from("/tmp/x/main.rs"));
        assert_eq!(doc.display_name(), "main.rs");
    }
}
