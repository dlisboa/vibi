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
use super::lsp::encoding;
use super::lsp_edits::{apply_text_edits, apply_workspace_edit};
use crate::commands::lsp::jump_to_item;
use crate::commands::operators::{OpRange, reflow_range, reindent_lines};
use crate::editor::document::DocId;
use crate::editor::lsp_state::{GotoKind, LspRequest, diagnostic_at};
use crate::editor::mode::Mode;
use crate::editor::quickfix::{Quickfix, QuickfixItem};
use crate::lsp::client::ServerId;
use crate::lsp::json::Json;
use crate::lsp::position::{Encoding, position_from_json, range_json};
use crate::lsp::protocol::{doc_id, hover_text, locations, text_document_position, uri_to_path};
use crate::obj;
use crate::term::backend::Backend;
use crate::ui::hover::Hover;
use crate::ui::menu::{ActionMenu, CompletionEntry, MenuKind};

/// What a request was for, to handle its reply.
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
    /// `:format`, `gq`.
    Format,
    /// Format-on-save (`:w`, `:wq`, `:x`).
    FormatOnSave,
    /// Completion of the word that starts at `start`.
    Completion {
        /// The first char of the word.
        start: usize,
    },
    /// `<C-k>`.
    SignatureHelp,
}

/// A request that waits for its reply.
#[derive(Debug, Clone, Copy)]
pub struct PendingRequest {
    kind: RequestKind,
    doc: DocId,
    version: i64,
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

impl<B: Backend> App<B> {
    /// Send each request in `Editor::lsp_requests`.
    pub(super) fn send_lsp_requests(&mut self) {
        for request in std::mem::take(&mut self.editor.lsp_requests) {
            match request {
                LspRequest::PickCodeAction(i) => self.pick_code_action(i),
                LspRequest::AcceptCompletion(i) => self.accept_completion(i),
                other => self.send_lsp_request(other),
            }
        }
    }

    /// The current document, if its server is ready and has it open.
    fn target(&self) -> Option<Target> {
        let lsp = self.lsp.as_ref()?;
        let (view, doc) = self.editor.current();
        let state = doc.lsp.as_ref().filter(|s| s.version > 0)?;
        let server = ServerId(state.server);
        let uri = lsp.open.get(&doc.id)?.1.clone();
        let enc = encoding(&lsp.registry, server);
        let pos = view.cursors.primary().pos.min(doc.text.len_chars());
        Some(Target {
            server,
            enc,
            uri,
            doc: doc.id,
            version: state.version,
            pos,
        })
    }

    fn send_lsp_request(&mut self, request: LspRequest) {
        if let LspRequest::Reindent(range) = request {
            return self.reindent(range);
        }
        if let LspRequest::Format(Some(range)) = request {
            return self.format_range(range);
        }
        let Some(t) = self.target() else {
            return self.editor.set_error("The language server is not ready");
        };
        let Some((method, params, kind)) = self.request_parts(request, &t) else {
            return;
        };
        let pending = PendingRequest {
            kind,
            doc: t.doc,
            version: t.version,
        };
        self.send_request(t.server, method, params, pending);
    }

    /// The method, params and kind of `request` at the target position.
    /// `None` for a request that sends nothing.
    fn request_parts(
        &mut self,
        request: LspRequest,
        t: &Target,
    ) -> Option<(&'static str, Json, RequestKind)> {
        let text = &self.editor.current().1.text;
        let mut at = text_document_position(&t.uri, text, t.pos, t.enc);
        Some(match request {
            LspRequest::Goto(goto) => (goto.method(), at, RequestKind::Goto(goto)),
            LspRequest::References => {
                at.set("context", obj! { "includeDeclaration" => true });
                ("textDocument/references", at, RequestKind::References)
            }
            LspRequest::Hover => ("textDocument/hover", at, RequestKind::Hover),
            LspRequest::Rename(name) => {
                at.set("newName", name);
                ("textDocument/rename", at, RequestKind::Rename)
            }
            LspRequest::CodeActions => (
                "textDocument/codeAction",
                self.code_action_params(t),
                RequestKind::CodeActions,
            ),
            LspRequest::Format(None) => {
                let (method, params) = self.format_params(t);
                (method, params, RequestKind::Format)
            }
            LspRequest::Format(Some(_))
            | LspRequest::Reindent(_)
            | LspRequest::PickCodeAction(_)
            | LspRequest::AcceptCompletion(_) => return None,
            LspRequest::Completion => {
                let start = word_start(text, t.pos);
                at.set("context", obj! { "triggerKind" => 1 });
                (
                    "textDocument/completion",
                    at,
                    RequestKind::Completion { start },
                )
            }
            LspRequest::SignatureHelp => {
                ("textDocument/signatureHelp", at, RequestKind::SignatureHelp)
            }
        })
    }

    /// Send a request to `server` and remember what it is for. Return its id.
    fn send_request(
        &mut self,
        server: ServerId,
        method: &str,
        params: Json,
        pending: PendingRequest,
    ) -> Option<u64> {
        let lsp = self.lsp.as_mut()?;
        let id = lsp.registry.request(server, method, params)?;
        lsp.pending.insert((server, id), pending);
        if matches!(pending.kind, RequestKind::Completion { .. }) {
            lsp.completion_waiting = true;
        }
        Some(id)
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
        let (method, params) = self.format_params(&t);
        let pending = PendingRequest {
            kind: RequestKind::FormatOnSave,
            doc: t.doc,
            version: t.version,
        };
        let Some(request_id) = self.send_request(t.server, method, params, pending) else {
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

    /// The params of `textDocument/codeAction`: the cursor position as
    /// the range, and the diagnostics under the cursor.
    fn code_action_params(&self, t: &Target) -> Json {
        let doc = self.editor.current().1;
        let diagnostics: Vec<Json> = diagnostic_at(&doc.diagnostics, t.pos)
            .into_iter()
            .map(|d| {
                let range = range_json(&doc.text, d.range.0, d.range.1, t.enc);
                obj! { "range" => range, "message" => d.message.as_str(), "severity" => d.severity.to_lsp() }
            })
            .collect();
        obj! {
            "textDocument" => doc_id(&t.uri),
            "range" => range_json(&doc.text, t.pos, t.pos, t.enc),
            "context" => obj! { "diagnostics" => diagnostics },
        }
    }

    /// `=`: ask the server to format `range`. If the server is not ready or
    /// cannot format a range, set the indent of the lines, as `=` does
    /// without a server.
    fn reindent(&mut self, (start, end): (usize, usize)) {
        let sent = self.target().and_then(|t| {
            let params = self.range_format_params(&t, start, end)?;
            Some((t, params))
        });
        let Some((t, params)) = sent else {
            let range = OpRange {
                start,
                end,
                linewise: true,
            };
            return reindent_lines(&mut self.editor, range);
        };
        let pending = PendingRequest {
            kind: RequestKind::Format,
            doc: t.doc,
            version: t.version,
        };
        self.send_request(t.server, "textDocument/rangeFormatting", params, pending);
    }

    /// `gq`: ask the server to format `range`. If the server is not ready or
    /// cannot format a range, reflow the lines (`reflow_range`).
    fn format_range(&mut self, (start, end): (usize, usize)) {
        let sent = self.target().and_then(|t| {
            let params = self.range_format_params(&t, start, end)?;
            Some((t, params))
        });
        let Some((t, params)) = sent else {
            let range = OpRange {
                start,
                end,
                linewise: true,
            };
            return reflow_range(&mut self.editor, range, None);
        };
        let pending = PendingRequest {
            kind: RequestKind::Format,
            doc: t.doc,
            version: t.version,
        };
        self.send_request(t.server, "textDocument/rangeFormatting", params, pending);
    }

    /// The params of `textDocument/rangeFormatting` for the chars `start`
    /// to `end`, or `None` if the server cannot format a range.
    fn range_format_params(&self, t: &Target, start: usize, end: usize) -> Option<Json> {
        let caps = &self.lsp.as_ref()?.registry.server(t.server)?.capabilities;
        let supported = caps
            .get("documentRangeFormattingProvider")
            .is_some_and(|v| !matches!(v, Json::Null | Json::Bool(false)));
        if !supported {
            return None;
        }
        let doc = self.editor.current().1;
        let opts = &self.editor.config.options;
        let options = obj! {
            "tabSize" => doc.effective_indent_width(opts),
            "insertSpaces" => doc.effective_expand_tab(opts),
        };
        let mut params = obj! { "textDocument" => doc_id(&t.uri), "options" => options };
        let text = &doc.text;
        params.set("range", range_json(text, start, end, t.enc));
        Some(params)
    }

    /// The method and params of a whole-buffer format request (`:format`).
    fn format_params(&self, t: &Target) -> (&'static str, Json) {
        let doc = self.editor.current().1;
        let opts = &self.editor.config.options;
        let options = obj! {
            "tabSize" => doc.effective_indent_width(opts),
            "insertSpaces" => doc.effective_expand_tab(opts),
        };
        let params = obj! { "textDocument" => doc_id(&t.uri), "options" => options };
        ("textDocument/formatting", params)
    }

    /// Act on the reply to a request of kind `pending.kind`.
    pub(super) fn on_reply(
        &mut self,
        server: ServerId,
        pending: PendingRequest,
        result: Result<Json, Json>,
    ) {
        if let (Some(lsp), RequestKind::Completion { .. }) = (self.lsp.as_mut(), pending.kind) {
            lsp.completion_waiting = false;
        }
        if pending.kind == RequestKind::FormatOnSave {
            return self.on_format_on_save(server, pending, result);
        }
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                let message = error
                    .get("message")
                    .and_then(Json::as_str)
                    .unwrap_or("request failed");
                return self.editor.set_error(format!("Language server: {message}"));
            }
        };
        let enc = self
            .lsp
            .as_ref()
            .map_or_else(Encoding::default, |l| encoding(&l.registry, server));
        match pending.kind {
            RequestKind::Goto(goto) => self.on_locations(&result, enc, goto.noun()),
            RequestKind::References => self.on_locations(&result, enc, "reference"),
            RequestKind::Hover => self.on_hover(&result),
            RequestKind::Rename => self.on_workspace_edit(&result, enc),
            RequestKind::CodeActions => self.on_code_actions(server, &result),
            RequestKind::Resolve => self.run_code_action(server, &result),
            RequestKind::ExecuteCommand | RequestKind::FormatOnSave => {}
            RequestKind::Format => self.on_format(pending, &result, enc),
            RequestKind::Completion { start } => self.on_completion(server, result, start),
            RequestKind::SignatureHelp => self.on_signature(&result),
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
        let line = text.char_to_line(pos);
        let content = text.line(line).to_string();
        let col = pos - text.line_to_char(line);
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
        self.layers.remove("hover");
        self.layers.push(Box::new(Hover::new(
            &text,
            self.last_cursor.unwrap_or((0, 0)),
        )));
    }

    fn on_workspace_edit(&mut self, result: &Json, enc: Encoding) {
        match apply_workspace_edit(&mut self.editor, result, enc) {
            Ok(0) => self.editor.set_info("Nothing to change"),
            Ok(files) => self.editor.set_info(format!("Changed {files} file(s)")),
            Err(message) => self.editor.set_error(message),
        }
    }

    fn on_code_actions(&mut self, server: ServerId, result: &Json) {
        let actions: Vec<Json> = result.as_arr().map_or_else(Vec::new, <[Json]>::to_vec);
        if actions.is_empty() {
            return self.editor.set_info("No code actions");
        }
        let titles = actions
            .iter()
            .map(|a| {
                a.get("title")
                    .and_then(Json::as_str)
                    .unwrap_or("?")
                    .to_string()
            })
            .collect();
        if let Some(lsp) = self.lsp.as_mut() {
            lsp.code_actions = actions.into_iter().map(|a| (server, a)).collect();
        }
        self.layers.push(Box::new(ActionMenu::new(
            MenuKind::CodeActions,
            titles,
            self.last_cursor.unwrap_or((0, 0)),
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
            let doc = self.editor.current().1.id;
            let pending = PendingRequest {
                kind: RequestKind::Resolve,
                doc,
                version: 0,
            };
            self.send_request(server, "codeAction/resolve", action, pending);
            return;
        }
        self.run_code_action(server, &action);
    }

    /// Apply the edit of a code action, then run its command.
    fn run_code_action(&mut self, server: ServerId, action: &Json) {
        let enc = self
            .lsp
            .as_ref()
            .map_or_else(Encoding::default, |l| encoding(&l.registry, server));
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
            let doc = self.editor.current().1.id;
            let pending = PendingRequest {
                kind: RequestKind::ExecuteCommand,
                doc,
                version: 0,
            };
            self.send_request(server, "workspace/executeCommand", params, pending);
        }
    }

    fn on_format(&mut self, pending: PendingRequest, result: &Json, enc: Encoding) {
        let doc = self.editor.docs.get(&pending.doc);
        if doc.and_then(|d| d.lsp.as_ref()).map(|l| l.version) != Some(pending.version) {
            return self.editor.set_error("The text changed: format again");
        }
        let edits = result.as_arr().unwrap_or_default();
        apply_text_edits(&mut self.editor, pending.doc, edits, enc);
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
        pending: PendingRequest,
        result: Result<Json, Json>,
    ) {
        let Some(save) = self.take_pending_save(pending.doc) else {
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
            .get(&pending.doc)
            .and_then(|d| d.lsp.as_ref())
            .is_some_and(|l| l.version == pending.version && l.changes.is_empty());
        if !unchanged {
            let msg = "Format skipped: text changed";
            return self.finish_save(save.doc, save.path.as_deref(), save.quit, Some(msg));
        }
        let enc = self
            .lsp
            .as_ref()
            .map_or_else(Encoding::default, |l| encoding(&l.registry, server));
        apply_text_edits(
            &mut self.editor,
            pending.doc,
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
            other => other
                .get("items")
                .and_then(Json::as_arr)
                .map_or_else(Vec::new, <[Json]>::to_vec),
        };
        let entries: Vec<CompletionEntry> = items.iter().map(completion_entry).collect();
        if let Some(lsp) = self.lsp.as_mut() {
            lsp.completion = Some(CompletionSession { server, items });
        }
        self.layers.remove("menu");
        let menu = ActionMenu::completion(start, entries, self.last_cursor.unwrap_or((0, 0)));
        self.layers.push(Box::new(menu));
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
        let enc = self
            .lsp
            .as_ref()
            .map_or_else(Encoding::default, |l| encoding(&l.registry, session.server));
        super::lsp_edits::apply_completion(&mut self.editor, item, enc);
    }

    fn on_signature(&mut self, result: &Json) {
        let active = result
            .get("activeSignature")
            .and_then(Json::as_usize)
            .unwrap_or(0);
        let signatures = result
            .get("signatures")
            .and_then(Json::as_arr)
            .unwrap_or_default();
        let sig = signatures.get(active).or(signatures.first());
        let Some(label) = sig.and_then(|s| s.get("label")?.as_str()) else {
            return self.editor.set_info("No signature");
        };
        self.editor.set_info(label.to_string());
        if let Some(doc) = sig.and_then(|s| extract_doc(s.get("documentation"))) {
            let md = format!("```\n{label}\n```\n\n{doc}");
            self.layers.remove("hover");
            self.layers.push(Box::new(Hover::new(
                &md,
                self.last_cursor.unwrap_or((0, 0)),
            )));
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
        let triggers = caps.and_then(|c| c.path(&["completionProvider", "triggerCharacters"]));
        let is_trigger = triggers
            .and_then(Json::as_arr)
            .unwrap_or_default()
            .iter()
            .any(|c| c.as_str() == Some(&typed.to_string()));
        let text = &self.editor.current().1.text;
        let word = t.pos - word_start(text, t.pos);
        if is_trigger || (is_word_char(typed) && word == 2) {
            self.editor.lsp_requests.push(LspRequest::Completion);
        }
    }
}

fn completion_entry(item: &Json) -> CompletionEntry {
    let label = item
        .get("label")
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    let kind = item
        .get("kind")
        .and_then(Json::as_u64)
        .and_then(|k| u8::try_from(k).ok());
    let detail = item
        .get("detail")
        .and_then(Json::as_str)
        .map(str::to_string);
    let doc = extract_doc(item.get("documentation"));
    CompletionEntry {
        label,
        kind,
        detail,
        doc,
    }
}

fn extract_doc(val: Option<&Json>) -> Option<String> {
    let val = val?;
    if let Some(s) = val.as_str() {
        return (!s.trim().is_empty()).then(|| s.to_string());
    }
    val.get("value")
        .and_then(Json::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The start of the word that ends at `pos`.
fn word_start(text: &Rope, pos: usize) -> usize {
    let mut start = pos.min(text.len_chars());
    while start > 0 && is_word_char(text.char(start - 1)) {
        start -= 1;
    }
    start
}
