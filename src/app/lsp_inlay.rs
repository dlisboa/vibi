//! Inlay hint requests: capability gating, debouncing, deduplication,
//! stale-reply rejection and server-initiated refreshes.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use super::App;
use super::lsp::server_of;
use super::lsp_features::RequestKind;
use crate::core::position::last_line;
use crate::editor::document::DocId;
use crate::lsp::client::ServerId;
use crate::lsp::json::Json;
use crate::lsp::position::Encoding;
use crate::lsp::protocol::{inlay_hint_params, inlay_hints_from, supports};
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
        self.invalidate(doc);
        self.latest_req.remove(&doc);
    }

    /// Force a fresh request for `doc` on the next sync.
    fn invalidate(&mut self, doc: DocId) {
        self.requested.remove(&doc);
        self.scheduled.remove(&doc);
    }

    /// Decide when to send the request `key` for `doc`. Return true to send
    /// it now. Else the server has answered it already, or it is scheduled.
    fn plan(&mut self, doc: DocId, key: InlayKey, now: Instant) -> bool {
        if self.requested.get(&doc) == Some(&key) {
            self.scheduled.remove(&doc);
            return false;
        }
        if !self.was_active || !self.requested.contains_key(&doc) {
            return true;
        }
        if self.scheduled.get(&doc).is_none_or(|(k, _)| *k != key) {
            let delay = Duration::from_millis(INLAY_HINT_DEBOUNCE_MS);
            self.scheduled.insert(doc, (key, now + delay));
        }
        false
    }

    /// Take out the scheduled requests whose deadline has passed at `now`.
    fn take_due(&mut self, now: Instant) -> Vec<(DocId, InlayKey)> {
        self.scheduled
            .extract_if(|_, (_, at)| *at <= now)
            .map(|(doc, (key, _))| (doc, key))
            .collect()
    }

    /// Remember that request `id` with `key` went out for `doc`.
    fn note_sent(&mut self, doc: DocId, key: InlayKey, id: u64) {
        self.requested.insert(doc, key);
        self.latest_req.insert(doc, id);
        self.scheduled.remove(&doc);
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
        let Some(lsp) = self.lsp.as_mut() else { return };
        if !self.editor.inlay_hints_active() {
            lsp.inlay.scheduled.clear();
            lsp.inlay.was_active = false;
            return;
        }
        let now = self.clock.now();
        for (doc_id, (start_line, end_line)) in visible_doc_ranges(&self.editor) {
            let Some(version) = self.inlay_capable_version(doc_id) else {
                continue;
            };
            let key = InlayKey {
                version,
                start_line,
                end_line,
            };
            let lsp = self.lsp.as_mut();
            if lsp.is_some_and(|l| l.inlay.plan(doc_id, key, now)) {
                self.send_inlay_hint_request(doc_id, key);
            }
        }
        if let Some(lsp) = self.lsp.as_mut() {
            lsp.inlay.was_active = true;
        }
    }

    /// Send any debounced inlay-hint requests whose deadline has passed.
    pub(super) fn poll_inlay_hints(&mut self) {
        if !self.editor.inlay_hints_active() {
            return;
        }
        let Some(lsp) = self.lsp.as_mut() else { return };
        for (doc_id, key) in lsp.inlay.take_due(self.clock.now()) {
            if self.inlay_capable_version(doc_id) == Some(key.version) {
                self.send_inlay_hint_request(doc_id, key);
            }
        }
    }

    /// Handle `workspace/inlayHint/refresh` from `server`.
    pub(super) fn on_inlay_hint_refresh(&mut self, server: ServerId) {
        let Some(lsp) = self.lsp.as_mut() else { return };
        for (&doc, (open_on, _)) in &lsp.open {
            if *open_on == server {
                lsp.inlay.invalidate(doc);
            }
        }
        self.sync_inlay_hints();
    }

    /// Handle the reply to `textDocument/inlayHint` request `request_id`,
    /// which was for `version` of `doc_id`. Drop a stale or inactive one.
    pub(super) fn on_inlay_hints(
        &mut self,
        request_id: u64,
        (doc_id, version): (DocId, i64),
        result: &Json,
        enc: Encoding,
    ) {
        if !self.editor.inlay_hints_active() {
            return;
        }
        let is_latest = self
            .lsp
            .as_ref()
            .is_some_and(|l| l.inlay.latest_req.get(&doc_id) == Some(&request_id));
        if !is_latest {
            return;
        }
        if let Some(doc) = self.editor.docs.get_mut(&doc_id)
            && doc.lsp_version() == Some(version)
        {
            doc.inlay_hints = inlay_hints_from(result, &doc.text, enc);
        }
    }

    /// Document version if `doc_id` is open on a ready server that advertises
    /// `inlayHintProvider`.
    fn inlay_capable_version(&self, doc_id: DocId) -> Option<i64> {
        let lsp = self.lsp.as_ref()?;
        let doc = self.editor.docs.get(&doc_id)?;
        let version = doc.lsp_version().filter(|&v| v > 0)?;
        let server = lsp.registry.server(server_of(doc)?)?;
        let capable = supports(&server.capabilities, "inlayHintProvider");
        (server.ready && server.alive && capable).then_some(version)
    }

    /// Send `textDocument/inlayHint` for `doc_id` and record its tracking state.
    fn send_inlay_hint_request(&mut self, doc_id: DocId, key: InlayKey) {
        let Some((server, uri, enc)) = self.lsp.as_ref().and_then(|lsp| {
            let (server, uri) = lsp.open.get(&doc_id)?;
            Some((*server, uri.clone(), lsp.registry.encoding(*server)))
        }) else {
            return;
        };
        let Some(doc) = self.editor.docs.get(&doc_id) else {
            return;
        };
        let params = inlay_hint_params(&uri, &doc.text, key.start_line, key.end_line, enc);
        let kind = RequestKind::InlayHints {
            doc: doc_id,
            version: key.version,
        };
        let sent = self.send_request(server, "textDocument/inlayHint", params, kind);
        if let (Some(id), Some(lsp)) = (sent, self.lsp.as_mut()) {
            lsp.inlay.note_sent(doc_id, key, id);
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
