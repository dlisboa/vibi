//! The LSP features: send the requests that commands push to
//! `Editor::lsp_requests`, and act on the replies.
//!
//! ```text
//! gd ──▶ Editor::lsp_requests ──▶ sync_lsp: didChange first, then the request
//!                                     │ pending[(server, id)] = RequestKind
//! reply ──▶ on_reply(kind) ──▶ jump │ quickfix │ popup │ menu │ workspace edit
//! ```
//!
//! The requests go after the document sync of the same event, so the
//! server always sees the text that the positions refer to. A reply for a
//! document that changed since the request (formatting) is dropped.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ropey::Rope;

use super::App;
use super::lsp::server_of;
use super::lsp_edits::{apply_completion, apply_text_edits, apply_workspace_edit};
use crate::commands::lsp::jump_to_item;
use crate::commands::operators::{reflow_range, reindent_lines};
use crate::core::chars::is_word;
use crate::core::op_range::OpRange;
use crate::core::position::{Pos, char_to_pos};
use crate::core::textobject::word_start;
use crate::editor::Editor;
use crate::editor::document::{DocId, Document};
use crate::editor::lsp_state::{GotoKind, LspRequest, diagnostic_at};
use crate::editor::mode::Mode;
use crate::editor::quickfix::{Quickfix, QuickfixItem};
use crate::lsp::client::ServerId;
use crate::lsp::json::Json;
use crate::lsp::position::{Encoding, position_from_json, range_json};
use crate::lsp::protocol::{
    doc_id, hover_text, locations, supports, text_document_position, uri_to_path,
};
use crate::obj;
use crate::term::backend::Backend;
use crate::ui::hover::Hover;
use crate::ui::menu::{ActionMenu, CompletionEntry, MenuKind};

/// What a request was for, and what the handler of its reply needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    /// `gd` and the other goto commands.
    Goto(GotoKind),
    /// `gr`.
    References,
    /// `K`.
    Hover,
    /// `<Space>r`.
    Rename,
    /// `<Space>a`.
    CodeActions,
    /// `codeAction/resolve` for a picked action without an edit.
    Resolve,
    /// `workspace/executeCommand`.
    ExecuteCommand,
    /// `:format`, `gq` and `=`, for one version of a document.
    Format {
        /// The document.
        doc: DocId,
        /// Its version when the request was sent.
        version: i64,
    },
    /// Format-on-save (`:w`, `:wq`, `:x`), for one version of a document.
    FormatOnSave {
        /// The document.
        doc: DocId,
        /// Its version when the request was sent.
        version: i64,
    },
    /// Completion of the word that starts at `start`.
    Completion {
        /// The first char of the word.
        start: usize,
    },
    /// `<C-k>`.
    SignatureHelp,
    /// `textDocument/inlayHint`, for one version of a document.
    InlayHints {
        /// The document.
        doc: DocId,
        /// Its version when the request was sent.
        version: i64,
    },
}

/// Maximum wait for an LSP format-on-save reply before writing unformatted.
pub(super) const FORMAT_ON_SAVE_TIMEOUT: Duration = Duration::from_secs(2);

/// A save waiting on an LSP `textDocument/formatting` reply.
#[derive(Debug, Clone)]
pub(super) struct PendingSave {
    pub(super) server: ServerId,
    pub(super) request_id: u64,
    pub(super) doc: DocId,
    pub(super) save_count: u64,
    pub(super) path: Option<PathBuf>,
    pub(super) quit: bool,
    pub(super) deadline: Instant,
}

/// The items of the open completion menu.
#[derive(Debug, Clone)]
pub struct CompletionSession {
    server: ServerId,
    items: Vec<Json>,
}

/// The current document and its ready server.
struct Target {
    server: ServerId,
    enc: Encoding,
    uri: String,
    doc: DocId,
    version: i64,
    pos: usize,
}

impl Target {
    /// The kind of a format request for this version of the document.
    fn format_kind(&self) -> RequestKind {
        RequestKind::Format {
            doc: self.doc,
            version: self.version,
        }
    }
}

impl<B: Backend> App<B> {
    /// Run each request in `Editor::lsp_requests`.
    pub(super) fn send_lsp_requests(&mut self) {
        for request in std::mem::take(&mut self.editor.lsp_requests) {
            self.run_lsp_request(request);
        }
    }

    fn run_lsp_request(&mut self, request: LspRequest) {
        match request {
            LspRequest::Goto(goto) => {
                self.request_at_cursor(goto.method(), RequestKind::Goto(goto), None);
            }
            LspRequest::References => {
                let context = obj! { "includeDeclaration" => true };
                self.request_at_cursor(
                    "textDocument/references",
                    RequestKind::References,
                    Some(("context", context)),
                );
            }
            LspRequest::Hover => {
                self.request_at_cursor("textDocument/hover", RequestKind::Hover, None);
            }
            LspRequest::Rename(name) => {
                let name = Some(("newName", Json::from(name)));
                self.request_at_cursor("textDocument/rename", RequestKind::Rename, name);
            }
            LspRequest::SignatureHelp => {
                let kind = RequestKind::SignatureHelp;
                self.request_at_cursor("textDocument/signatureHelp", kind, None);
            }
            LspRequest::Completion => self.request_completion(),
            LspRequest::AcceptCompletion(index) => self.accept_completion(index),
            LspRequest::CodeActions => self.request_code_actions(),
            LspRequest::PickCodeAction(index) => self.pick_code_action(index),
            LspRequest::Format(None) => self.format_buffer(),
            LspRequest::Format(Some(range)) => self.format_range(range, reflow_range),
            LspRequest::Reindent(range) => self.format_range(range, reindent_lines),
        }
    }

    /// The current document, if its server is ready and has it open.
    fn target(&self) -> Option<Target> {
        let lsp = self.lsp.as_ref()?;
        let (view, doc) = self.editor.current();
        let version = doc.lsp_version().filter(|&v| v > 0)?;
        let server = server_of(doc)?;
        let uri = lsp.open.get(&doc.id)?.1.clone();
        let enc = lsp.registry.encoding(server);
        let pos = view.cursors.primary().pos.min(doc.text.len_chars());
        Some(Target {
            server,
            enc,
            uri,
            doc: doc.id,
            version,
            pos,
        })
    }

    /// As `target`, with a message if there is none.
    fn target_or_error(&mut self) -> Option<Target> {
        let target = self.target();
        if target.is_none() {
            self.editor.set_error("The language server is not ready");
        }
        target
    }

    /// Send `method` with the document and the cursor position, plus one
    /// `extra` field of the params.
    fn request_at_cursor(&mut self, method: &str, kind: RequestKind, extra: Option<(&str, Json)>) {
        let Some(t) = self.target_or_error() else {
            return;
        };
        let text = &self.editor.current().1.text;
        let mut params = text_document_position(&t.uri, text, t.pos, t.enc);
        if let Some((key, value)) = extra {
            params.set(key, value);
        }
        self.send_request(t.server, method, params, kind);
    }

    /// True unless the server explicitly disables whole-document formatting.
    fn supports_formatting(&self, server: ServerId) -> bool {
        let Some(caps) = self
            .lsp
            .as_ref()
            .and_then(|l| l.registry.server(server))
            .map(|s| &s.capabilities)
        else {
            return false;
        };
        !matches!(
            caps.get("documentFormattingProvider"),
            Some(Json::Bool(false) | Json::Null)
        )
    }

    /// Format-on-save via LSP: sync pending changes, request formatting, and
    /// defer saving until the reply or `FORMAT_ON_SAVE_TIMEOUT`. If no ready
    /// server can format the buffer, save immediately.
    pub(super) fn run_format_and_save(&mut self, path: Option<PathBuf>, quit: bool) {
        let doc_id = self.editor.current().1.id;
        if let Some(lsp) = self.lsp.as_mut() {
            super::lsp::sync_doc(lsp, &mut self.editor, doc_id);
        }
        let Some(t) = self.target().filter(|t| self.supports_formatting(t.server)) else {
            return self.finish_save(doc_id, path.as_deref(), quit, None);
        };
        if let Some(prev) = self.lsp.as_mut().and_then(|l| l.pending_save.take())
            && let Some(lsp) = self.lsp.as_mut()
        {
            lsp.pending.remove(&(prev.server, prev.request_id));
        }
        let params = self.format_params(&t);
        let kind = RequestKind::FormatOnSave {
            doc: t.doc,
            version: t.version,
        };
        let Some(request_id) = self.send_request(t.server, "textDocument/formatting", params, kind)
        else {
            return self.finish_save(doc_id, path.as_deref(), quit, None);
        };
        let save_count = self.editor.current().1.save_count();
        let deadline = self.clock.now() + FORMAT_ON_SAVE_TIMEOUT;
        if let Some(lsp) = self.lsp.as_mut() {
            lsp.pending_save = Some(PendingSave {
                server: t.server,
                request_id,
                doc: t.doc,
                save_count,
                path,
                quit,
                deadline,
            });
        }
    }

    /// Write `doc` to disk, show the status or format error, and quit if asked.
    pub(super) fn finish_save(
        &mut self,
        doc: DocId,
        path: Option<&Path>,
        quit: bool,
        format_error: Option<&str>,
    ) {
        let use_ec = self.editor.config.options.editorconfig;
        let focus_view = self.editor.focus;
        let focused = self
            .editor
            .views
            .get(&focus_view)
            .is_some_and(|v| v.doc == doc);
        let Some(document) = self.editor.docs.get_mut(&doc) else {
            return;
        };
        let cursors = focused
            .then(|| {
                self.editor
                    .views
                    .get_mut(&focus_view)
                    .map(|v| &mut v.cursors)
            })
            .flatten();
        match document.save_with_options(path, false, use_ec, cursors) {
            Ok(written) => {
                match format_error {
                    Some(err) => self.editor.set_error(format!("{err} ({written})")),
                    None => self.editor.set_info(written),
                }
                if quit
                    && self.editor.current().1.id == doc
                    && let Err(e) = crate::commands::ex::files::quit_after_write(&mut self.editor)
                {
                    self.editor.set_error(e);
                }
            }
            Err(err) => self.editor.set_error(err),
        }
    }

    /// Flush a timed-out format-on-save by writing the buffer unformatted.
    pub(super) fn check_format_save_timeout(&mut self, now: Instant) {
        let Some(lsp) = self.lsp.as_mut() else { return };
        let Some(save) = lsp.pending_save.take_if(|s| now >= s.deadline) else {
            return;
        };
        lsp.pending.remove(&(save.server, save.request_id));
        let already_saved = self
            .editor
            .docs
            .get(&save.doc)
            .is_none_or(|d| d.save_count() != save.save_count);
        if already_saved {
            return;
        }
        self.finish_save(
            save.doc,
            save.path.as_deref(),
            save.quit,
            Some("Format on save timed out"),
        );
        self.sync_lsp();
    }

    /// Ask for the completions of the word before the cursor.
    fn request_completion(&mut self) {
        let (view, doc) = self.editor.current();
        let cursor = view.cursors.primary().pos.min(doc.text.len_chars());
        let kind = RequestKind::Completion {
            start: word_start(&doc.text, cursor),
        };
        let context = obj! { "triggerKind" => 1 };
        self.request_at_cursor("textDocument/completion", kind, Some(("context", context)));
    }

    /// Ask for the code actions at the cursor, with the diagnostics there.
    fn request_code_actions(&mut self) {
        let Some(t) = self.target_or_error() else {
            return;
        };
        let doc = self.editor.current().1;
        let diagnostics: Vec<Json> = diagnostic_at(&doc.diagnostics, t.pos)
            .into_iter()
            .map(|d| {
                let range = range_json(&doc.text, d.range.0, d.range.1, t.enc);
                obj! { "range" => range, "message" => d.message.as_str(), "severity" => d.severity.to_lsp() }
            })
            .collect();
        let params = obj! {
            "textDocument" => doc_id(&t.uri),
            "range" => range_json(&doc.text, t.pos, t.pos, t.enc),
            "context" => obj! { "diagnostics" => diagnostics },
        };
        self.send_request(
            t.server,
            "textDocument/codeAction",
            params,
            RequestKind::CodeActions,
        );
    }

    /// `:format`: ask the server to format the whole document.
    fn format_buffer(&mut self) {
        let Some(t) = self.target_or_error() else {
            return;
        };
        let params = self.format_params(&t);
        self.send_request(t.server, "textDocument/formatting", params, t.format_kind());
    }

    /// `gq` and `=`: ask the server to format the chars `start..end`. If the
    /// server is not ready or cannot format a range, run `fallback` on the
    /// lines, as without a server.
    fn format_range(&mut self, (start, end): (usize, usize), fallback: fn(&mut Editor, OpRange)) {
        let Some(t) = self.target().filter(|t| self.can_format_a_range(t.server)) else {
            let range = OpRange {
                start,
                end,
                linewise: true,
            };
            return fallback(&mut self.editor, range);
        };
        let mut params = self.format_params(&t);
        let text = &self.editor.current().1.text;
        params.set("range", range_json(text, start, end, t.enc));
        self.send_request(
            t.server,
            "textDocument/rangeFormatting",
            params,
            t.format_kind(),
        );
    }

    fn can_format_a_range(&self, server: ServerId) -> bool {
        self.lsp
            .as_ref()
            .and_then(|l| l.registry.server(server))
            .is_some_and(|s| supports(&s.capabilities, "documentRangeFormattingProvider"))
    }

    /// The params that both format requests have: the document and its
    /// indent options.
    fn format_params(&self, t: &Target) -> Json {
        let doc = self.editor.current().1;
        let opts = &self.editor.config.options;
        let options = obj! {
            "tabSize" => doc.effective_indent_width(opts),
            "insertSpaces" => doc.effective_expand_tab(opts),
        };
        obj! { "textDocument" => doc_id(&t.uri), "options" => options }
    }

    /// Send a request to `server` and remember what it is for. Return its
    /// id, or `None` if the server does not run.
    pub(super) fn send_request(
        &mut self,
        server: ServerId,
        method: &str,
        params: Json,
        kind: RequestKind,
    ) -> Option<u64> {
        let lsp = self.lsp.as_mut()?;
        let id = lsp.registry.request(server, method, params)?;
        lsp.pending.insert((server, id), kind);
        if matches!(kind, RequestKind::Completion { .. }) {
            lsp.completion_waiting = true;
        }
        Some(id)
    }

    /// The position encoding of `server`.
    fn encoding(&self, server: ServerId) -> Encoding {
        self.lsp
            .as_ref()
            .map_or_default(|l| l.registry.encoding(server))
    }

    /// Act on the reply to a request of kind `kind`.
    pub(super) fn on_reply(
        &mut self,
        server: ServerId,
        request_id: u64,
        kind: RequestKind,
        result: Result<Json, Json>,
    ) {
        if let (Some(lsp), RequestKind::Completion { .. }) = (self.lsp.as_mut(), kind) {
            lsp.completion_waiting = false;
        }
        if let RequestKind::FormatOnSave { doc, version } = kind {
            return self.on_format_on_save(server, doc, version, result);
        }
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                if matches!(kind, RequestKind::InlayHints { .. }) {
                    return;
                }
                let message = error.get_str("message").unwrap_or("request failed");
                return self.editor.set_error(format!("Language server: {message}"));
            }
        };
        let enc = self.encoding(server);
        match kind {
            RequestKind::Goto(goto) => self.on_locations(&result, enc, goto.noun()),
            RequestKind::References => self.on_locations(&result, enc, "reference"),
            RequestKind::Hover => self.on_hover(&result),
            RequestKind::Rename => self.on_workspace_edit(&result, enc),
            RequestKind::CodeActions => self.on_code_actions(server, &result),
            RequestKind::Resolve => self.run_code_action(server, &result),
            RequestKind::ExecuteCommand | RequestKind::FormatOnSave { .. } => {}
            RequestKind::Format { doc, version } => self.on_format(doc, version, &result, enc),
            RequestKind::Completion { start } => self.on_completion(server, result, start),
            RequestKind::SignatureHelp => self.on_signature(&result),
            RequestKind::InlayHints { doc, version } => {
                self.on_inlay_hints(request_id, (doc, version), &result, enc);
            }
        }
    }

    /// One location: jump there. Several: open a picker with them (a
    /// title from `noun`, for example `references`). The quickfix list also
    /// has them, for `]q` and `[q`.
    fn on_locations(&mut self, result: &Json, enc: Encoding, noun: &str) {
        let items: Vec<QuickfixItem> = locations(result)
            .iter()
            .filter_map(|(uri, range)| self.quickfix_item(uri, range, enc))
            .collect();
        match items.as_slice() {
            [] => self.editor.set_error(format!("No {noun} found")),
            [item] => {
                jump_to_item(&mut self.editor, item);
                self.editor.center_pending = true;
            }
            _ => {
                self.open_locations(&format!("{noun}s"), &items);
                self.editor.quickfix = Quickfix { items, index: 0 };
            }
        }
    }

    /// A quickfix item for a location. The text of the file comes from its
    /// document, or from the disk if it is not open.
    fn quickfix_item(&self, uri: &str, range: &Json, enc: Encoding) -> Option<QuickfixItem> {
        let path = uri_to_path(uri)?;
        let open = self.editor.docs.values().find(|d| {
            d.path
                .as_deref()
                .and_then(|p| std::path::absolute(p).ok())
                .as_deref()
                == Some(path.as_path())
        });
        let text = match open {
            Some(doc) => doc.text.clone(),
            None => Rope::from_str(&std::fs::read_to_string(&path).ok()?),
        };
        let pos = position_from_json(&text, range.get("start")?, enc)?;
        let Pos { line, col } = char_to_pos(&text, pos);
        let content = text.line(line).to_string();
        Some(QuickfixItem {
            path,
            line,
            col,
            text: content.trim().to_string(),
        })
    }

    fn on_hover(&mut self, result: &Json) {
        let text = hover_text(result);
        if text.is_empty() {
            return self.editor.set_info("No information");
        }
        self.show_hover(&text);
    }

    /// Show Markdown `text` in the hover popup at the cursor.
    fn show_hover(&mut self, text: &str) {
        self.layers.replace(Hover::new(text, self.last_cursor));
    }

    fn on_workspace_edit(&mut self, result: &Json, enc: Encoding) {
        match apply_workspace_edit(&mut self.editor, result, enc) {
            Ok(0) => self.editor.set_info("Nothing to change"),
            Ok(files) => self.editor.set_info(format!("Changed {files} file(s)")),
            Err(message) => self.editor.set_error(message),
        }
    }

    fn on_code_actions(&mut self, server: ServerId, result: &Json) {
        let actions = result.as_arr().unwrap_or_default();
        if actions.is_empty() {
            return self.editor.set_info("No code actions");
        }
        let titles = actions
            .iter()
            .map(|a| a.get_str("title").unwrap_or("?").to_string())
            .collect();
        if let Some(lsp) = self.lsp.as_mut() {
            lsp.code_actions = actions.iter().map(|a| (server, a.clone())).collect();
        }
        self.layers.push(Box::new(ActionMenu::new(
            MenuKind::CodeActions,
            titles,
            self.last_cursor,
        )));
    }

    /// The pick in the code action menu.
    fn pick_code_action(&mut self, index: usize) {
        let Some((server, action)) = self
            .lsp
            .as_ref()
            .and_then(|l| l.code_actions.get(index).cloned())
        else {
            return;
        };
        let needs_resolve = action.get("edit").is_none() && action.get("command").is_none();
        if needs_resolve && action.get("data").is_some() {
            self.send_request(server, "codeAction/resolve", action, RequestKind::Resolve);
        } else {
            self.run_code_action(server, &action);
        }
    }

    /// Apply the edit of a code action, then run its command.
    fn run_code_action(&mut self, server: ServerId, action: &Json) {
        let enc = self.encoding(server);
        if let Some(edit) = action.get("edit") {
            self.on_workspace_edit(edit, enc);
        }
        let command = match action.get("command") {
            Some(Json::Str(_)) => Some(action.clone()),
            Some(command @ Json::Obj(_)) => Some(command.clone()),
            _ => None,
        };
        if let Some(command) = command {
            let params = obj! {
                "command" => command.get("command").cloned().unwrap_or(Json::Null),
                "arguments" => command.get("arguments").cloned().unwrap_or(Json::Arr(Vec::new())),
            };
            self.send_request(
                server,
                "workspace/executeCommand",
                params,
                RequestKind::ExecuteCommand,
            );
        }
    }

    /// Apply the edits of a format reply to `doc`, if its text is still
    /// the `version` of the request.
    fn on_format(&mut self, doc: DocId, version: i64, result: &Json, enc: Encoding) {
        let now = self.editor.docs.get(&doc).and_then(Document::lsp_version);
        if now != Some(version) {
            return self.editor.set_error("The text changed: format again");
        }
        let edits = result.as_arr().unwrap_or_default();
        apply_text_edits(&mut self.editor, doc, edits, enc);
    }

    /// Take the pending save for `doc` if no newer save has already completed.
    fn take_pending_save(&mut self, doc: DocId) -> Option<PendingSave> {
        let save = self.lsp.as_mut()?.pending_save.take_if(|s| s.doc == doc)?;
        let current = self.editor.docs.get(&save.doc)?.save_count();
        (current == save.save_count).then_some(save)
    }

    fn on_format_on_save(
        &mut self,
        server: ServerId,
        doc: DocId,
        version: i64,
        result: Result<Json, Json>,
    ) {
        let Some(save) = self.take_pending_save(doc) else {
            return;
        };
        let Ok(result) = result else {
            let msg = result
                .err()
                .and_then(|e| e.get("message").and_then(Json::as_str).map(str::to_string))
                .unwrap_or_else(|| "request failed".to_string());
            let err = format!("Language server: {msg}");
            return self.finish_save(save.doc, save.path.as_deref(), save.quit, Some(&err));
        };
        let unchanged = self
            .editor
            .docs
            .get(&doc)
            .and_then(|d| d.lsp.as_ref())
            .is_some_and(|l| l.version == version && l.changes.is_empty());
        if !unchanged {
            let msg = "Format skipped: text changed";
            return self.finish_save(save.doc, save.path.as_deref(), save.quit, Some(msg));
        }
        let enc = self.encoding(server);
        apply_text_edits(
            &mut self.editor,
            doc,
            result.as_arr().unwrap_or_default(),
            enc,
        );
        self.finish_save(save.doc, save.path.as_deref(), save.quit, None);
    }

    fn on_completion(&mut self, server: ServerId, result: Json, start: usize) {
        if !self.completion_still_wanted(start) {
            return;
        }
        let items: Vec<Json> = match result {
            Json::Arr(items) => items,
            list => list.get_items("items").to_vec(),
        };
        let entries: Vec<CompletionEntry> = items.iter().map(completion_entry).collect();
        if let Some(lsp) = self.lsp.as_mut() {
            lsp.completion = Some(CompletionSession { server, items });
        }
        self.layers
            .replace(ActionMenu::completion(start, entries, self.last_cursor));
        self.layers.prune(&self.editor);
    }

    /// True if a completion reply for the word at `start` still fits:
    /// insert mode, and the cursor is still in that word. If the word under
    /// the cursor is another one, ask again for it.
    fn completion_still_wanted(&mut self, start: usize) -> bool {
        let (view, doc) = self.editor.current();
        let cursor = view.cursors.primary().pos.min(doc.text.len_chars());
        if self.editor.mode != Mode::Insert || cursor < start {
            return false;
        }
        let current = word_start(&doc.text, cursor);
        if current != start && cursor - current >= 2 {
            self.editor.lsp_requests.push(LspRequest::Completion);
        }
        current == start
    }

    /// Apply completion item `index`: replace the typed word with its
    /// text, and apply its additional edits, as one change of the insert
    /// session.
    fn accept_completion(&mut self, index: usize) {
        let Some(session) = self.lsp.as_mut().and_then(|l| l.completion.take()) else {
            return;
        };
        let Some(item) = session.items.get(index) else {
            return;
        };
        let enc = self.encoding(session.server);
        apply_completion(&mut self.editor, item, enc);
    }

    fn on_signature(&mut self, result: &Json) {
        let active = result
            .get("activeSignature")
            .and_then(Json::as_usize)
            .unwrap_or(0);
        let signatures = result.get_items("signatures");
        let sig = signatures.get(active).or(signatures.first());
        let Some(label) = sig.and_then(|s| s.get_str("label")) else {
            return self.editor.set_info("No signature");
        };
        self.editor.set_info(label.to_string());
        if let Some(doc) = sig.and_then(documentation) {
            self.show_hover(&format!("```\n{label}\n```\n\n{doc}"));
        }
    }

    /// After a char typed in insert mode: ask for completion at a trigger
    /// char of the server, or when the word reaches 2 chars.
    pub(super) fn auto_complete(&mut self, typed: char) {
        let Some(lsp) = self.lsp.as_ref() else { return };
        if lsp.completion_waiting || self.layers.has("menu") || self.editor.mode != Mode::Insert {
            return;
        }
        let Some(t) = self.target() else { return };
        let caps = lsp.registry.server(t.server).map(|s| &s.capabilities);
        let is_trigger = caps
            .and_then(|c| c.get("completionProvider"))
            .is_some_and(|p| {
                let typed = Json::from(typed.to_string());
                p.get_items("triggerCharacters").contains(&typed)
            });
        let text = &self.editor.current().1.text;
        let word = t.pos - word_start(text, t.pos);
        if is_trigger || (is_word(typed) && word == 2) {
            self.editor.lsp_requests.push(LspRequest::Completion);
        }
    }
}

fn completion_entry(item: &Json) -> CompletionEntry {
    let kind = item.get("kind").and_then(Json::as_u64);
    CompletionEntry {
        label: item.get_str("label").unwrap_or("").to_string(),
        kind: kind.and_then(|k| u8::try_from(k).ok()),
        detail: item.get_str("detail").map(str::to_string),
        doc: documentation(item),
    }
}

/// The `documentation` of a completion item or a signature: a string or a
/// `MarkupContent`. `None` if it is blank.
fn documentation(item: &Json) -> Option<String> {
    let doc = item.get("documentation")?;
    let text = doc.as_str().or_else(|| doc.get_str("value"))?;
    (!text.trim().is_empty()).then(|| text.to_string())
}
