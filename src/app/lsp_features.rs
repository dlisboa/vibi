//! The LSP features: route requests across attached servers by
//! capability, merge multi-server replies, and act on the results.
//!
//! ```text
//! gd ──▶ Editor::lsp_requests ──▶ sync_lsp: didChange first, then the request
//!                                     │ pending[(server, id)] = PendingRequest
//! reply ──▶ on_reply ──▶ jump │ quickfix │ popup │ menu │ workspace edit
//! ```
//!
//! Single-response requests (`definition`, `hover`, `rename`,
//! `formatting`, `rangeFormatting`, `signatureHelp`) route to the first
//! attached ready server that advertises the capability. Multi-result
//! requests (`references`, `codeAction`, `completion`, `documentSymbol`)
//! fan out to every capable server and merge replies in server order.

use std::collections::HashSet;

use ropey::Rope;

use super::App;
use super::lsp::encoding;
use super::lsp_edits::{apply_text_edits, apply_workspace_edit};
use crate::commands::lsp::jump_to_item;
use crate::commands::operators::{OpRange, reindent_lines};
use crate::editor::document::DocId;
use crate::editor::lsp_state::{GotoKind, LspRequest, diagnostic_at};
use crate::editor::mode::Mode;
use crate::editor::quickfix::{Quickfix, QuickfixItem};
use crate::lsp::client::ServerId;
use crate::lsp::json::Json;
use crate::lsp::position::{Encoding, position_from_json, range_json};
use crate::lsp::protocol::{
    doc_id, document_symbols, hover_text, locations, text_document_position, uri_to_path,
};
use crate::obj;
use crate::term::backend::Backend;
use crate::ui::hover::Hover;
use crate::ui::menu::{ActionMenu, CompletionEntry, MenuKind};

/// What a single-server request was for, to handle its reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    /// `gd` and the other goto commands.
    Goto(GotoKind),
    /// `K`.
    Hover,
    /// `<Space>r`.
    Rename,
    /// `codeAction/resolve` for a picked action without an edit.
    Resolve,
    /// `workspace/executeCommand`.
    ExecuteCommand,
    /// `:format`, `gq`, `=`.
    Format,
    /// `<C-k>`.
    SignatureHelp,
}

/// A request that waits for its reply.
#[derive(Debug, Clone, Copy)]
pub enum PendingRequest {
    /// A request routed to one server.
    Single {
        /// What the request was for.
        kind: RequestKind,
        /// The target document.
        doc: DocId,
        /// The document version on that server at request time.
        version: i64,
    },
    /// One leg of a multi-server batch request.
    Batch {
        /// Key in `LspState::batches`.
        batch_id: u64,
        /// Server priority slot in the batch.
        slot: usize,
    },
}

impl PendingRequest {
    /// The batch id, if this request belongs to a batch.
    pub(super) fn batch_id(self) -> Option<u64> {
        match self {
            Self::Batch { batch_id, .. } => Some(batch_id),
            Self::Single { .. } => None,
        }
    }
}

/// Accumulated replies of a multi-server batch request, indexed by server
/// priority slot so merged output is deterministic regardless of reply order.
#[derive(Debug)]
pub enum BatchData {
    /// `gr`: quickfix locations per server slot.
    References(Vec<Option<Vec<QuickfixItem>>>),
    /// `<Space>a`: `(server, action)` pairs per server slot.
    CodeActions(Vec<Option<Vec<(ServerId, Json)>>>),
    /// Completion for the word at `start`: `(server, item)` pairs per slot.
    Completion {
        /// First char of the word being completed.
        start: usize,
        /// Replies per server slot.
        slots: Vec<Option<Vec<(ServerId, Json)>>>,
    },
    /// `<Space>s`: `(char_pos, label)` pairs for `doc` per server slot.
    DocumentSymbols {
        /// The document that requested symbols.
        doc: DocId,
        /// Replies per server slot.
        slots: Vec<Option<Vec<(usize, String)>>>,
    },
}

impl BatchData {
    fn tag(&self) -> u8 {
        match self {
            Self::References(_) => 0,
            Self::CodeActions(_) => 1,
            Self::Completion { .. } => 2,
            Self::DocumentSymbols { .. } => 3,
        }
    }
}

/// A multi-server request waiting for all capable servers to reply.
#[derive(Debug)]
pub struct PendingBatch {
    data: BatchData,
    remaining: usize,
    errors: Vec<String>,
}

/// The items of the open completion menu, each tagged with its server.
#[derive(Debug, Clone)]
pub struct CompletionSession {
    items: Vec<(ServerId, Json)>,
}

/// One ready, open server attached to the current document.
struct Target {
    server: ServerId,
    enc: Encoding,
    uri: String,
    doc: DocId,
    version: i64,
    pos: usize,
}

impl<B: Backend> App<B> {
    /// True if at least one ready attached server for the current document
    /// advertises `capability`.
    pub(super) fn has_capable_server(&self, capability: &str) -> bool {
        !self.capable_targets(capability).is_empty()
    }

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

    /// True if at least one server attached to the current doc is open.
    fn any_ready_server(&self) -> bool {
        let Some(lsp) = self.lsp.as_ref() else {
            return false;
        };
        let doc = self.editor.current().1;
        doc.lsp
            .iter()
            .any(|s| s.version > 0 && lsp.open.contains_key(&(doc.id, ServerId(s.server))))
    }

    /// All ready, open servers for the current doc that advertise `capability`,
    /// in `LspConfig::servers` preference order.
    fn capable_targets(&self, capability: &str) -> Vec<Target> {
        let Some(lsp) = self.lsp.as_ref() else {
            return Vec::new();
        };
        let (view, doc) = self.editor.current();
        let pos = view.cursors.primary().pos.min(doc.text.len_chars());
        doc.lsp
            .iter()
            .filter(|s| s.version > 0)
            .filter_map(|s| {
                let server = ServerId(s.server);
                if !lsp.registry.supports(server, capability) {
                    return None;
                }
                let uri = lsp.open.get(&(doc.id, server))?.clone();
                Some(Target {
                    server,
                    enc: encoding(&lsp.registry, server),
                    uri,
                    doc: doc.id,
                    version: s.version,
                    pos,
                })
            })
            .collect()
    }

    fn send_lsp_request(&mut self, request: LspRequest) {
        match request {
            LspRequest::Reindent(range) => self.reindent(range),
            LspRequest::References => self.send_batch_references(),
            LspRequest::CodeActions => self.send_batch_code_actions(),
            LspRequest::Completion => self.send_batch_completion(),
            LspRequest::DocumentSymbols => self.send_batch_document_symbols(),
            other => self.send_single_request(other),
        }
    }

    fn send_single_request(&mut self, request: LspRequest) {
        if !self.any_ready_server() {
            return self.editor.set_error("The language server is not ready");
        }
        let Some((cap, missing_msg)) = single_capability(&request) else {
            return;
        };
        let Some(t) = self.capable_targets(cap).into_iter().next() else {
            return self.editor.set_error(missing_msg);
        };
        let Some((method, params, kind)) = self.single_parts(request, &t) else {
            return;
        };
        let pending = PendingRequest::Single {
            kind,
            doc: t.doc,
            version: t.version,
        };
        self.send_request(t.server, method, params, pending);
    }

    fn single_parts(
        &self,
        request: LspRequest,
        t: &Target,
    ) -> Option<(&'static str, Json, RequestKind)> {
        let text = &self.editor.current().1.text;
        let mut at = text_document_position(&t.uri, text, t.pos, t.enc);
        Some(match request {
            LspRequest::Goto(goto) => (goto.method(), at, RequestKind::Goto(goto)),
            LspRequest::Hover => ("textDocument/hover", at, RequestKind::Hover),
            LspRequest::Rename(name) => {
                at.set("newName", name);
                ("textDocument/rename", at, RequestKind::Rename)
            }
            LspRequest::Format(None) => (
                "textDocument/formatting",
                self.format_options_params(&t.uri),
                RequestKind::Format,
            ),
            LspRequest::Format(Some((start, end))) => (
                "textDocument/rangeFormatting",
                self.range_format_params(t, start, end),
                RequestKind::Format,
            ),
            LspRequest::SignatureHelp => {
                ("textDocument/signatureHelp", at, RequestKind::SignatureHelp)
            }
            _ => return None,
        })
    }

    fn send_batch_references(&mut self) {
        let Some(targets) = self.require_batch_targets("referencesProvider", "references") else {
            return;
        };
        let data = BatchData::References(vec![None; targets.len()]);
        self.dispatch_batch(&targets, "textDocument/references", data, |app, t| {
            let text = &app.editor.current().1.text;
            let mut at = text_document_position(&t.uri, text, t.pos, t.enc);
            at.set("context", obj! { "includeDeclaration" => true });
            at
        });
    }

    fn send_batch_code_actions(&mut self) {
        let Some(targets) = self.require_batch_targets("codeActionProvider", "code actions") else {
            return;
        };
        let data = BatchData::CodeActions(vec![None; targets.len()]);
        self.dispatch_batch(&targets, "textDocument/codeAction", data, |app, t| {
            app.code_action_params(t)
        });
    }

    fn send_batch_completion(&mut self) {
        let Some(targets) = self.require_batch_targets("completionProvider", "completion") else {
            return;
        };
        let start = word_start(&self.editor.current().1.text, targets[0].pos);
        let data = BatchData::Completion {
            start,
            slots: vec![None; targets.len()],
        };
        let sent = self.dispatch_batch(&targets, "textDocument/completion", data, |app, t| {
            let text = &app.editor.current().1.text;
            let mut at = text_document_position(&t.uri, text, t.pos, t.enc);
            at.set("context", obj! { "triggerKind" => 1 });
            at
        });
        if sent > 0
            && let Some(lsp) = self.lsp.as_mut()
        {
            lsp.completion_waiting = true;
        }
    }

    fn send_batch_document_symbols(&mut self) {
        let targets = self.capable_targets("documentSymbolProvider");
        if targets.is_empty() {
            return self.open_syntax_symbols();
        }
        let doc = targets[0].doc;
        let data = BatchData::DocumentSymbols {
            doc,
            slots: vec![None; targets.len()],
        };
        self.dispatch_batch(&targets, "textDocument/documentSymbol", data, |_app, t| {
            obj! { "textDocument" => doc_id(&t.uri) }
        });
    }

    fn require_batch_targets(&mut self, capability: &str, feature: &str) -> Option<Vec<Target>> {
        if !self.any_ready_server() {
            self.editor.set_error("The language server is not ready");
            return None;
        }
        let targets = self.capable_targets(capability);
        if targets.is_empty() {
            self.editor
                .set_error(format!("No language server supports {feature}"));
            return None;
        }
        Some(targets)
    }

    fn dispatch_batch(
        &mut self,
        targets: &[Target],
        method: &str,
        data: BatchData,
        make_params: impl Fn(&Self, &Target) -> Json,
    ) -> usize {
        let tag = data.tag();
        let params: Vec<(ServerId, Json)> = targets
            .iter()
            .map(|t| (t.server, make_params(self, t)))
            .collect();
        let Some(lsp) = self.lsp.as_mut() else {
            return 0;
        };
        lsp.batches.retain(|_, b| b.data.tag() != tag);
        let batch_id = lsp.next_batch;
        lsp.next_batch += 1;
        let mut sent = 0;
        for (slot, (server, p)) in params.into_iter().enumerate() {
            if let Some(req_id) = lsp.registry.request(server, method, p) {
                lsp.pending
                    .insert((server, req_id), PendingRequest::Batch { batch_id, slot });
                sent += 1;
            }
        }
        if sent > 0 {
            lsp.batches.insert(
                batch_id,
                PendingBatch {
                    data,
                    remaining: sent,
                    errors: Vec::new(),
                },
            );
        }
        sent
    }

    /// Send a single request to `server` and remember what it is for.
    fn send_request(
        &mut self,
        server: ServerId,
        method: &str,
        params: Json,
        pending: PendingRequest,
    ) {
        let Some(lsp) = self.lsp.as_mut() else { return };
        if let Some(id) = lsp.registry.request(server, method, params) {
            lsp.pending.insert((server, id), pending);
        }
    }

    /// The params of `textDocument/codeAction`: the cursor position as
    /// the range, and that server's diagnostics under the cursor.
    fn code_action_params(&self, t: &Target) -> Json {
        let doc = self.editor.current().1;
        let pool = doc.server_diagnostics(t.server.0);
        let diagnostics: Vec<Json> = diagnostic_at(pool, t.pos)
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

    /// `=`: ask the first capable server to format `range`, else set the
    /// indent of the lines as `=` does without a server.
    fn reindent(&mut self, (start, end): (usize, usize)) {
        let Some(t) = self
            .capable_targets("documentRangeFormattingProvider")
            .into_iter()
            .next()
        else {
            let range = OpRange {
                start,
                end,
                linewise: true,
            };
            return reindent_lines(&mut self.editor, range);
        };
        let params = self.range_format_params(&t, start, end);
        let pending = PendingRequest::Single {
            kind: RequestKind::Format,
            doc: t.doc,
            version: t.version,
        };
        self.send_request(t.server, "textDocument/rangeFormatting", params, pending);
    }

    fn format_options_params(&self, uri: &str) -> Json {
        let opts = &self.editor.config.options;
        let options = obj! { "tabSize" => opts.tab_width, "insertSpaces" => opts.expand_tab };
        obj! { "textDocument" => doc_id(uri), "options" => options }
    }

    fn range_format_params(&self, t: &Target, start: usize, end: usize) -> Json {
        let mut params = self.format_options_params(&t.uri);
        let text = &self.editor.current().1.text;
        params.set("range", range_json(text, start, end, t.enc));
        params
    }

    /// Act on the reply to `pending` from `server`.
    pub(super) fn on_reply(
        &mut self,
        server: ServerId,
        pending: PendingRequest,
        result: Result<Json, Json>,
    ) {
        match pending {
            PendingRequest::Single { kind, doc, version } => {
                self.on_single_reply(server, kind, doc, version, result);
            }
            PendingRequest::Batch { batch_id, slot } => {
                self.on_batch_reply(server, batch_id, slot, result);
            }
        }
    }

    fn on_single_reply(
        &mut self,
        server: ServerId,
        kind: RequestKind,
        doc: DocId,
        version: i64,
        result: Result<Json, Json>,
    ) {
        let result = match result {
            Ok(result) => result,
            Err(error) => return self.editor.set_error(format_error(&error)),
        };
        let enc = self.server_encoding(server);
        match kind {
            RequestKind::Goto(goto) => self.on_locations(&result, enc, goto.noun()),
            RequestKind::Hover => self.on_hover(&result),
            RequestKind::Rename => self.on_workspace_edit(&result, enc),
            RequestKind::Resolve => self.run_code_action(server, &result),
            RequestKind::ExecuteCommand => {}
            RequestKind::Format => self.on_format(server, doc, version, &result, enc),
            RequestKind::SignatureHelp => self.on_signature(&result),
        }
    }

    fn on_batch_reply(
        &mut self,
        server: ServerId,
        batch_id: u64,
        slot: usize,
        result: Result<Json, Json>,
    ) {
        let enc = self.server_encoding(server);
        let finished = match result {
            Ok(val) => self.store_batch_result(server, batch_id, slot, val, enc),
            Err(err) => self.store_batch_error(batch_id, format_error(&err)),
        };
        if let Some(batch) = finished {
            self.finish_batch(batch);
        }
    }

    /// A server exited or stopped while part of `batch_id`. Decrement the
    /// remaining count and finish the batch if no other servers are pending.
    pub(super) fn on_batch_server_lost(&mut self, batch_id: u64) {
        let finished = self.lsp.as_mut().and_then(|lsp| {
            let batch = lsp.batches.get_mut(&batch_id)?;
            batch.remaining = batch.remaining.saturating_sub(1);
            (batch.remaining == 0)
                .then(|| lsp.batches.remove(&batch_id))
                .flatten()
        });
        if let Some(batch) = finished {
            self.finish_batch(batch);
        }
    }

    fn store_batch_result(
        &mut self,
        server: ServerId,
        batch_id: u64,
        slot: usize,
        val: Json,
        enc: Encoding,
    ) -> Option<PendingBatch> {
        let parsed = self.parse_batch_slot(server, batch_id, val, enc)?;
        let lsp = self.lsp.as_mut()?;
        let batch = lsp.batches.get_mut(&batch_id)?;
        place_slot(&mut batch.data, slot, parsed);
        batch.remaining = batch.remaining.saturating_sub(1);
        (batch.remaining == 0)
            .then(|| lsp.batches.remove(&batch_id))
            .flatten()
    }

    fn parse_batch_slot(
        &self,
        server: ServerId,
        batch_id: u64,
        val: Json,
        enc: Encoding,
    ) -> Option<ParsedSlot> {
        let data = &self.lsp.as_ref()?.batches.get(&batch_id)?.data;
        Some(match data {
            BatchData::References(_) => ParsedSlot::Refs(
                locations(&val)
                    .iter()
                    .filter_map(|(uri, range)| self.quickfix_item(uri, range, enc))
                    .collect(),
            ),
            BatchData::CodeActions(_) => {
                ParsedSlot::Actions(val.as_arr().map_or_else(Vec::new, |a| {
                    a.iter().map(|x| (server, x.clone())).collect()
                }))
            }
            BatchData::Completion { .. } => ParsedSlot::Completions(
                completion_items(val)
                    .into_iter()
                    .map(|item| (server, item))
                    .collect(),
            ),
            BatchData::DocumentSymbols { doc, .. } => ParsedSlot::Symbols(
                self.editor
                    .docs
                    .get(doc)
                    .map_or_else(Vec::new, |d| document_symbols(&val, &d.text, enc)),
            ),
        })
    }

    fn store_batch_error(&mut self, batch_id: u64, message: String) -> Option<PendingBatch> {
        let lsp = self.lsp.as_mut()?;
        let batch = lsp.batches.get_mut(&batch_id)?;
        batch.errors.push(message);
        batch.remaining = batch.remaining.saturating_sub(1);
        (batch.remaining == 0)
            .then(|| lsp.batches.remove(&batch_id))
            .flatten()
    }

    fn finish_batch(&mut self, batch: PendingBatch) {
        match batch.data {
            BatchData::References(slots) => self.finish_references(slots, &batch.errors),
            BatchData::CodeActions(slots) => self.finish_code_actions(slots, &batch.errors),
            BatchData::Completion { start, slots } => self.finish_completion(start, slots),
            BatchData::DocumentSymbols { doc, slots } => self.finish_document_symbols(doc, slots),
        }
    }

    fn finish_references(&mut self, slots: Vec<Option<Vec<QuickfixItem>>>, errors: &[String]) {
        let mut seen = HashSet::new();
        let items: Vec<QuickfixItem> = slots
            .into_iter()
            .flatten()
            .flatten()
            .filter(|i| seen.insert((i.path.clone(), i.line, i.col)))
            .collect();
        if items.is_empty()
            && let Some(err) = errors.first()
        {
            return self.editor.set_error(err.clone());
        }
        self.show_locations(items, "reference");
    }

    fn finish_code_actions(
        &mut self,
        slots: Vec<Option<Vec<(ServerId, Json)>>>,
        errors: &[String],
    ) {
        let actions: Vec<(ServerId, Json)> = slots.into_iter().flatten().flatten().collect();
        if actions.is_empty() {
            if let Some(err) = errors.first() {
                self.editor.set_error(err.clone());
            } else {
                self.editor.set_info("No code actions");
            }
            return;
        }
        let titles = actions
            .iter()
            .map(|(_, a)| {
                a.get("title")
                    .and_then(Json::as_str)
                    .unwrap_or("?")
                    .to_string()
            })
            .collect();
        if let Some(lsp) = self.lsp.as_mut() {
            lsp.code_actions = actions;
        }
        self.layers.push(Box::new(ActionMenu::new(
            MenuKind::CodeActions,
            titles,
            self.last_cursor.unwrap_or((0, 0)),
        )));
    }

    fn finish_completion(&mut self, start: usize, slots: Vec<Option<Vec<(ServerId, Json)>>>) {
        if let Some(lsp) = self.lsp.as_mut() {
            lsp.completion_waiting = false;
        }
        if !self.completion_still_wanted(start) {
            return;
        }
        let mut seen = HashSet::new();
        let items: Vec<(ServerId, Json)> = slots
            .into_iter()
            .flatten()
            .flatten()
            .filter(|(_, item)| {
                let key = (
                    item.get("label")
                        .and_then(Json::as_str)
                        .unwrap_or("")
                        .to_string(),
                    item.get("detail")
                        .and_then(Json::as_str)
                        .map(str::to_string),
                );
                seen.insert(key)
            })
            .collect();
        let entries: Vec<CompletionEntry> =
            items.iter().map(|(_, i)| completion_entry(i)).collect();
        if let Some(lsp) = self.lsp.as_mut() {
            lsp.completion = Some(CompletionSession { items });
        }
        self.layers.remove("menu");
        let menu = ActionMenu::completion(start, entries, self.last_cursor.unwrap_or((0, 0)));
        self.layers.push(Box::new(menu));
        self.layers.prune(&self.editor);
    }

    fn finish_document_symbols(&mut self, doc: DocId, slots: Vec<Option<Vec<(usize, String)>>>) {
        let mut symbols: Vec<(usize, String)> = slots.into_iter().flatten().flatten().collect();
        symbols.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        symbols.dedup();
        self.open_document_symbols(doc, symbols);
    }

    fn server_encoding(&self, server: ServerId) -> Encoding {
        self.lsp
            .as_ref()
            .map_or_else(Encoding::default, |l| encoding(&l.registry, server))
    }

    fn on_locations(&mut self, result: &Json, enc: Encoding, noun: &str) {
        let items: Vec<QuickfixItem> = locations(result)
            .iter()
            .filter_map(|(uri, range)| self.quickfix_item(uri, range, enc))
            .collect();
        self.show_locations(items, noun);
    }

    /// One location: jump there. Several: open a picker with them (a
    /// title from `noun`, for example `references`). The quickfix list also
    /// has them, for `]q` and `[q`.
    fn show_locations(&mut self, items: Vec<QuickfixItem>, noun: &str) {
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
            let pending = PendingRequest::Single {
                kind: RequestKind::Resolve,
                doc,
                version: 0,
            };
            return self.send_request(server, "codeAction/resolve", action, pending);
        }
        self.run_code_action(server, &action);
    }

    /// Apply the edit of a code action, then run its command.
    fn run_code_action(&mut self, server: ServerId, action: &Json) {
        let enc = self.server_encoding(server);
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
            let pending = PendingRequest::Single {
                kind: RequestKind::ExecuteCommand,
                doc,
                version: 0,
            };
            self.send_request(server, "workspace/executeCommand", params, pending);
        }
    }

    fn on_format(
        &mut self,
        server: ServerId,
        doc_id: DocId,
        version: i64,
        result: &Json,
        enc: Encoding,
    ) {
        let current = self
            .editor
            .docs
            .get(&doc_id)
            .and_then(|d| d.lsp.iter().find(|l| l.server == server.0))
            .map(|l| (l.version, l.changes.is_empty()));
        if current != Some((version, true)) {
            return self.editor.set_error("The text changed: format again");
        }
        let edits = result.as_arr().unwrap_or_default();
        apply_text_edits(&mut self.editor, doc_id, edits, enc);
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

    /// Apply completion item `index` using its originating server's encoding.
    fn accept_completion(&mut self, index: usize) {
        let Some(session) = self.lsp.as_mut().and_then(|l| l.completion.take()) else {
            return;
        };
        let Some((server, item)) = session.items.get(index) else {
            return;
        };
        let enc = self.server_encoding(*server);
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
    /// char of any capable server, or when the word reaches 2 chars.
    pub(super) fn auto_complete(&mut self, typed: char) {
        let Some(lsp) = self.lsp.as_ref() else { return };
        if lsp.completion_waiting || self.layers.has("menu") || self.editor.mode != Mode::Insert {
            return;
        }
        let targets = self.capable_targets("completionProvider");
        if targets.is_empty() {
            return;
        }
        let typed_str = typed.to_string();
        let is_trigger = targets.iter().any(|t| {
            lsp.registry
                .server(t.server)
                .and_then(|s| {
                    s.capabilities
                        .path(&["completionProvider", "triggerCharacters"])
                })
                .and_then(Json::as_arr)
                .is_some_and(|arr| arr.iter().any(|c| c.as_str() == Some(typed_str.as_str())))
        });
        let text = &self.editor.current().1.text;
        let word = targets[0].pos - word_start(text, targets[0].pos);
        if is_trigger || (is_word_char(typed) && word == 2) {
            self.editor.lsp_requests.push(LspRequest::Completion);
        }
    }
}

enum ParsedSlot {
    Refs(Vec<QuickfixItem>),
    Actions(Vec<(ServerId, Json)>),
    Completions(Vec<(ServerId, Json)>),
    Symbols(Vec<(usize, String)>),
}

fn place_slot(data: &mut BatchData, slot: usize, parsed: ParsedSlot) {
    match (data, parsed) {
        (BatchData::References(slots), ParsedSlot::Refs(v)) => slots[slot] = Some(v),
        (BatchData::CodeActions(slots), ParsedSlot::Actions(v))
        | (BatchData::Completion { slots, .. }, ParsedSlot::Completions(v)) => {
            slots[slot] = Some(v);
        }
        (BatchData::DocumentSymbols { slots, .. }, ParsedSlot::Symbols(v)) => {
            slots[slot] = Some(v);
        }
        _ => {}
    }
}

fn single_capability(request: &LspRequest) -> Option<(&'static str, String)> {
    Some(match request {
        LspRequest::Goto(g) => (
            g.capability(),
            format!("No language server supports {}", g.noun()),
        ),
        LspRequest::Hover => (
            "hoverProvider",
            "No language server supports hover".to_string(),
        ),
        LspRequest::Rename(_) => (
            "renameProvider",
            "No language server supports rename".to_string(),
        ),
        LspRequest::Format(None) => (
            "documentFormattingProvider",
            "No language server supports formatting".to_string(),
        ),
        LspRequest::Format(Some(_)) => (
            "documentRangeFormattingProvider",
            "The language server cannot format a range".to_string(),
        ),
        LspRequest::SignatureHelp => (
            "signatureHelpProvider",
            "No language server supports signature help".to_string(),
        ),
        _ => return None,
    })
}

fn format_error(error: &Json) -> String {
    let message = error
        .get("message")
        .and_then(Json::as_str)
        .unwrap_or("request failed");
    format!("Language server: {message}")
}

fn completion_items(result: Json) -> Vec<Json> {
    match result {
        Json::Arr(items) => items,
        other => other
            .get("items")
            .and_then(Json::as_arr)
            .map_or_else(Vec::new, <[Json]>::to_vec),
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
