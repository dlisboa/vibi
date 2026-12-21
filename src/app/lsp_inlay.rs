//! Inlay hint requests: capability gating, debouncing, deduplication,
//! stale-reply rejection and server-initiated refreshes.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use super::App;
use super::lsp::encoding;
use super::lsp_features::{PendingRequest, RequestKind};
use crate::core::position::last_line;
use crate::editor::document::DocId;
use crate::lsp::client::ServerId;
use crate::lsp::json::Json;
use crate::lsp::position::Encoding;
use crate::lsp::protocol::{inlay_hint_params, inlay_hints_from, supports_inlay_hints};
use crate::term::backend::Backend;

/// Debounce delay after an edit or scroll while inlay hints are active.
pub const INLAY_HINT_DEBOUNCE_MS: u64 = 100;

/// What an inlay-hint request covered: one document version and inclusive
/// visible line range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct InlayKey {
    version: i64,
    start_line: usize,
    end_line: usize,
}

/// Per-document inlay-hint scheduling state inside `LspState`.
#[derive(Debug, Default)]
pub struct InlayHintTracker {
    was_active: bool,
    requested: HashMap<DocId, InlayKey>,
    scheduled: HashMap<DocId, (InlayKey, Instant)>,
    latest_req: HashMap<DocId, u64>,
}

impl InlayHintTracker {
    /// Earliest debounce deadline across all scheduled documents.
    pub(super) fn next_deadline(&self) -> Option<Instant> {
        self.scheduled.values().map(|(_, at)| *at).min()
    }

    /// Drop tracking state for one closed or detached document.
    pub(super) fn clear_doc(&mut self, doc: DocId) {
        self.requested.remove(&doc);
        self.scheduled.remove(&doc);
        self.latest_req.remove(&doc);
    }

    /// Force a fresh request for `docs` on the next sync.
    pub(super) fn invalidate_docs(&mut self, docs: &[DocId]) {
        for &doc in docs {
            self.requested.remove(&doc);
            self.scheduled.remove(&doc);
        }
    }
}

impl<B: Backend> App<B> {
    /// When the next debounced inlay-hint request is due.
    pub(super) fn inlay_hint_deadline(&self) -> Option<Instant> {
        self.lsp.as_ref()?.inlay.next_deadline()
    }

    /// Ensure visible open documents have up-to-date inlay-hint requests.
    ///
    /// Toggling hints on or opening a document sends immediately. Edits and
    /// scrolls while hints are already active debounce for
    /// `INLAY_HINT_DEBOUNCE_MS`. Unchanged `(version, visible range)` pairs
    /// are deduplicated.
    pub(super) fn sync_inlay_hints(&mut self) {
        if !self.editor.inlay_hints_active() {
            if let Some(lsp) = self.lsp.as_mut() {
                lsp.inlay.scheduled.clear();
                lsp.inlay.was_active = false;
            }
            return;
        }
        let Some(was_active) = self.lsp.as_ref().map(|l| l.inlay.was_active) else {
            return;
        };
        let visible = visible_doc_ranges(&self.editor);
        let now = self.clock.now();
        let mut send_now = Vec::new();
        for (doc_id, (start_line, end_line)) in visible {
            if let Some(key) =
                self.plan_doc_inlay_hint(doc_id, start_line, end_line, was_active, now)
            {
                send_now.push((doc_id, key));
            }
        }
        if let Some(lsp) = self.lsp.as_mut() {
            lsp.inlay.was_active = true;
        }
        for (doc_id, key) in send_now {
            self.send_inlay_hint_request(doc_id, key);
        }
    }

    /// Decide whether `doc_id` should send immediately, debounce, or skip.
    fn plan_doc_inlay_hint(
        &mut self,
        doc_id: DocId,
        start_line: usize,
        end_line: usize,
        was_active: bool,
        now: Instant,
    ) -> Option<InlayKey> {
        let version = self.inlay_capable_version(doc_id)?;
        let key = InlayKey {
            version,
            start_line,
            end_line,
        };
        let lsp = self.lsp.as_mut()?;
        if lsp.inlay.requested.get(&doc_id) == Some(&key) {
            lsp.inlay.scheduled.remove(&doc_id);
            return None;
        }
        if !was_active || !lsp.inlay.requested.contains_key(&doc_id) {
            return Some(key);
        }
        if lsp
            .inlay
            .scheduled
            .get(&doc_id)
            .is_none_or(|(k, _)| *k != key)
        {
            let delay = Duration::from_millis(INLAY_HINT_DEBOUNCE_MS);
            lsp.inlay.scheduled.insert(doc_id, (key, now + delay));
        }
        None
    }

    /// Send any debounced inlay-hint requests whose deadline has passed.
    pub(super) fn poll_inlay_hints(&mut self) {
        if !self.editor.inlay_hints_active() {
            return;
        }
        let now = self.clock.now();
        let due: Vec<(DocId, InlayKey)> = self.lsp.as_mut().map_or_default(|lsp| {
            let ready: Vec<(DocId, InlayKey)> = lsp
                .inlay
                .scheduled
                .iter()
                .filter(|(_, (_, at))| *at <= now)
                .map(|(&doc, &(key, _))| (doc, key))
                .collect();
            for (doc, _) in &ready {
                lsp.inlay.scheduled.remove(doc);
            }
            ready
        });
        for (doc_id, key) in due {
            if self.inlay_capable_version(doc_id) == Some(key.version) {
                self.send_inlay_hint_request(doc_id, key);
            }
        }
    }

    /// Handle `workspace/inlayHint/refresh` from `server`.
    pub(super) fn on_inlay_hint_refresh(&mut self, server: ServerId) {
        let Some(lsp) = self.lsp.as_mut() else { return };
        let docs: Vec<DocId> = lsp
            .open
            .iter()
            .filter(|(_, (srv, _))| *srv == server)
            .map(|(&doc, _)| doc)
            .collect();
        lsp.inlay.invalidate_docs(&docs);
        self.sync_inlay_hints();
    }

    /// Handle a `textDocument/inlayHint` reply, dropping stale or inactive ones.
    pub(super) fn on_inlay_hints(
        &mut self,
        request_id: u64,
        pending: PendingRequest,
        result: &Json,
        enc: Encoding,
    ) {
        if !self.editor.inlay_hints_active() {
            return;
        }
        let is_latest = self
            .lsp
            .as_ref()
            .and_then(|l| l.inlay.latest_req.get(&pending.doc).copied())
            == Some(request_id);
        if !is_latest {
            return;
        }
        let Some(doc) = self.editor.docs.get_mut(&pending.doc) else {
            return;
        };
        if doc.lsp.as_ref().map(|l| l.version) != Some(pending.version) {
            return;
        }
        doc.inlay_hints = inlay_hints_from(result, &doc.text, enc);
    }

    /// Document version if `doc_id` is open on a ready server that advertises
    /// `inlayHintProvider`.
    fn inlay_capable_version(&self, doc_id: DocId) -> Option<i64> {
        let lsp = self.lsp.as_ref()?;
        let doc = self.editor.docs.get(&doc_id)?;
        let state = doc.lsp.as_ref().filter(|s| s.version > 0)?;
        let server = lsp.registry.server(ServerId(state.server))?;
        (server.ready && server.alive && supports_inlay_hints(&server.capabilities))
            .then_some(state.version)
    }

    /// Send `textDocument/inlayHint` for `doc_id` and record its tracking state.
    fn send_inlay_hint_request(&mut self, doc_id: DocId, key: InlayKey) {
        let Some((server, uri, enc)) = self.lsp.as_ref().and_then(|lsp| {
            let (server, uri) = lsp.open.get(&doc_id)?;
            Some((*server, uri.clone(), encoding(&lsp.registry, *server)))
        }) else {
            return;
        };
        let Some(doc) = self.editor.docs.get(&doc_id) else {
            return;
        };
        let params = inlay_hint_params(&uri, &doc.text, key.start_line, key.end_line, enc);
        let Some(lsp) = self.lsp.as_mut() else { return };
        if let Some(req_id) = lsp
            .registry
            .request(server, "textDocument/inlayHint", params)
        {
            lsp.pending.insert(
                (server, req_id),
                PendingRequest::new(RequestKind::InlayHints, doc_id, key.version),
            );
            lsp.inlay.requested.insert(doc_id, key);
            lsp.inlay.latest_req.insert(doc_id, req_id);
            lsp.inlay.scheduled.remove(&doc_id);
        }
    }
}

/// Union of visible inclusive line ranges per open document across all views.
fn visible_doc_ranges(editor: &crate::editor::Editor) -> BTreeMap<DocId, (usize, usize)> {
    let mut ranges: BTreeMap<DocId, (usize, usize)> = BTreeMap::new();
    for view in editor.views.values() {
        let Some(doc) = editor.docs.get(&view.doc) else {
            continue;
        };
        let last = last_line(&doc.text);
        let top = view.top_line.min(last);
        let height = usize::from(view.text_area().h).max(1);
        let end = top.saturating_add(height - 1).min(last);
        ranges
            .entry(view.doc)
            .and_modify(|(s, e)| {
                *s = (*s).min(top);
                *e = (*e).max(end);
            })
            .or_insert((top, end));
    }
    ranges
}
