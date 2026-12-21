//! The app side of the LSP client: route server events, and keep the
//! servers in sync with the documents.
//!
//! `sync_lsp` runs after each event. For each document it compares the
//! editor state with what the server has seen:
//!
//! | Document state | Sent |
//! |---|---|
//! | has a path and a language, no server yet | start the server (`Registry::ensure_for`) |
//! | server ready, not opened (`DocLsp::version == 0`) | `didOpen` with version 1 |
//! | `DocLsp::changes` not empty | one `didChange`, version + 1 |
//! | `DocLsp::saved` | `didSave` |
//! | the document is gone | `didClose` |
//!
//! The changes wait in the document until the server is ready, so every
//! position uses the encoding that the server chose.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use super::App;
use super::lsp_features::{CompletionSession, PendingRequest};
use crate::config::lsp::LspConfig;
use crate::editor::document::{DocId, Document};
use crate::editor::language::language_for;
use crate::editor::lsp_state::{DocLsp, LspChange};
use crate::editor::{Editor, LspAction};
use crate::event::Event;
use crate::lsp::client::{LspEvent, ServerId, Spawner, log_path};
use crate::lsp::json::Json;
use crate::lsp::position::Encoding;
use crate::lsp::protocol::{
    changeset_to_lsp_edits, diagnostics_from, doc_id, path_to_uri, text_document_item,
};
use crate::lsp::registry::{Incoming, Registry};
use crate::obj;
use crate::term::backend::Backend;

/// The arguments of `App::enable_lsp`, kept until the first frame.
pub struct DeferredLsp(
    pub(super) LspConfig,
    pub(super) Spawner,
    pub(super) Sender<Event>,
);

impl std::fmt::Debug for DeferredLsp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DeferredLsp")
    }
}

/// The LSP state of the app.
pub struct LspState {
    /// The servers.
    pub registry: Registry,
    /// The requests that wait for a reply (`lsp_features`).
    pub(super) pending: HashMap<(ServerId, u64), PendingRequest>,
    /// The documents that a server has open, and their URIs.
    pub(super) open: HashMap<DocId, (ServerId, String)>,
    /// Documents without a server for their current path, so that the
    /// search runs once until the path changes.
    no_server: HashMap<DocId, Option<PathBuf>>,
    /// The code actions of the open menu, with their server.
    pub(super) code_actions: Vec<(ServerId, Json)>,
    /// The completion items of the open menu.
    pub(super) completion: Option<CompletionSession>,
    /// True while a completion request waits, so typing sends no more.
    pub(super) completion_waiting: bool,
}

impl std::fmt::Debug for LspState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LspState")
            .field("registry", &self.registry)
            .finish_non_exhaustive()
    }
}

impl<B: Backend> App<B> {
    /// Keep the language server set-up for `run`, which does it after the
    /// first frame. Use it so that the server never delays the first frame.
    pub fn defer_lsp(&mut self, config: LspConfig, spawner: Spawner, events: Sender<Event>) {
        self.deferred_lsp = Some(DeferredLsp(config, spawner, events));
    }

    /// Start the LSP client. Server messages go to `events`, the channel
    /// of the main loop.
    pub fn enable_lsp(&mut self, config: LspConfig, spawner: Spawner, events: Sender<Event>) {
        self.lsp = Some(LspState {
            registry: Registry::new(config, spawner, events),
            pending: HashMap::new(),
            open: HashMap::new(),
            no_server: HashMap::new(),
            code_actions: Vec::new(),
            completion: None,
            completion_waiting: false,
        });
        self.sync_lsp();
    }

    /// Handle a message or the exit of server `id`.
    pub(super) fn on_lsp_event(&mut self, id: ServerId, event: LspEvent) {
        let Some(lsp) = self.lsp.as_mut() else { return };
        let incoming = match event {
            LspEvent::Message(msg) => lsp.registry.on_message(id, &msg),
            LspEvent::Exited(reason) => {
                let prefix = format!("{}:", id.0);
                self.editor
                    .lsp_activity
                    .tokens
                    .retain(|t| !t.starts_with(&prefix));
                if let Some(language) = lsp.registry.on_exit(id) {
                    let detail = last_log_line(language).unwrap_or(reason);
                    let text = format!("The {language} language server exited: {detail}");
                    self.editor.set_error(text);
                }
                return;
            }
        };
        match incoming {
            Some(Incoming::Response {
                id: request,
                result,
            }) => {
                if let Some(pending) = lsp.pending.remove(&(id, request)) {
                    self.on_reply(id, pending, result);
                }
            }
            Some(Incoming::Notification { method, params }) => {
                self.on_notification(id, &method, &params);
            }
            Some(Incoming::Initialized) | None => {}
        }
    }

    fn on_notification(&mut self, id: ServerId, method: &str, params: &Json) {
        match method {
            "textDocument/publishDiagnostics" => self.on_diagnostics(id, params),
            "$/progress" => self.on_progress(id, params),
            "window/showMessage" => {
                if let Some(text) = params.get("message").and_then(Json::as_str) {
                    self.editor.set_info(text.to_string());
                }
            }
            _ => {}
        }
    }

    /// `$/progress`: remember which work has begun and not ended. The
    /// title, the message and the percentage are not shown (see
    /// `LspActivity`), so `report` changes nothing.
    fn on_progress(&mut self, server: ServerId, params: &Json) {
        let token = match params.get("token") {
            Some(Json::Str(s)) => s.clone(),
            Some(Json::Int(n)) => n.to_string(),
            _ => return,
        };
        let key = format!("{}:{token}", server.0);
        let tokens = &mut self.editor.lsp_activity.tokens;
        match params.path(&["value", "kind"]).and_then(Json::as_str) {
            Some("begin") if !tokens.contains(&key) => tokens.push(key),
            Some("end") => tokens.retain(|t| *t != key),
            _ => {}
        }
    }

    fn on_diagnostics(&mut self, id: ServerId, params: &Json) {
        let Some(lsp) = self.lsp.as_ref() else { return };
        let uri = params.get("uri").and_then(Json::as_str).unwrap_or("");
        let Some(doc_id) = lsp
            .open
            .iter()
            .find(|(_, (_, u))| u == uri)
            .map(|(d, _)| *d)
        else {
            return;
        };
        let enc = encoding(&lsp.registry, id);
        if let Some(doc) = self.editor.docs.get_mut(&doc_id) {
            doc.diagnostics = diagnostics_from(params, &doc.text, enc);
        }
    }

    /// `:lsp-log`, `:lsp-start`, `:lsp-restart`, `:lsp-stop` for the
    /// current buffer.
    pub(super) fn run_lsp_action(&mut self, action: LspAction) {
        let doc = self.editor.current().1;
        let language = doc
            .path
            .as_deref()
            .and_then(|p| language_for(p, &first_line(&doc.text)));
        let server = doc.lsp.as_ref().map(|l| ServerId(l.server));
        match (action, server) {
            (LspAction::Log, _) => self.open_log(language),
            (LspAction::Stop, None) => {
                self.editor
                    .set_error("No language server is running for this buffer");
            }
            (LspAction::Restart, None) => self
                .editor
                .set_error("No language server is running for this buffer (:lsp-start starts one)"),
            (LspAction::Start, None) => self.start_server(),
            (LspAction::Start, Some(id)) => {
                let language = self
                    .lsp
                    .as_ref()
                    .and_then(|l| l.registry.server(id))
                    .map_or("", |s| s.language);
                self.editor
                    .set_info(format!("The {language} language server is running already"));
            }
            (LspAction::Stop, Some(id)) => self.stop_server(id, false),
            (LspAction::Restart, Some(id)) => self.stop_server(id, true),
        }
    }

    /// `:lsp-start`: try to attach a server to the current buffer again.
    /// A server that was stopped or failed before gets a new try.
    fn start_server(&mut self) {
        let Some(lsp) = self.lsp.as_mut() else { return };
        lsp.registry.forget_failures();
        lsp.no_server.remove(&self.editor.current().1.id);
        self.sync_lsp();
        let doc = self.editor.current().1;
        let started = doc
            .lsp
            .as_ref()
            .and_then(|l| self.lsp.as_ref()?.registry.server(ServerId(l.server)))
            .map(|s| s.language);
        match started {
            Some(language) => self
                .editor
                .set_info(format!("Started the {language} language server")),
            None => self
                .editor
                .set_error("No language server for this buffer, or it did not start"),
        }
    }

    fn open_log(&mut self, language: Option<&str>) {
        let Some(path) = language.and_then(log_path) else {
            return self.editor.set_error("No language server for this buffer");
        };
        match self.editor.with_jump(|ed| ed.open_unmodifiable(&path)) {
            Ok(message) => self.editor.set_info(message),
            Err(message) => self.editor.set_error(message),
        }
    }

    /// Stop server `id` and detach its documents. With `restart`, the next
    /// sync starts it again.
    fn stop_server(&mut self, id: ServerId, restart: bool) {
        let Some(lsp) = self.lsp.as_mut() else { return };
        let language = lsp.registry.server(id).map_or("", |s| s.language);
        lsp.registry.stop(id);
        lsp.open.retain(|_, (server, _)| *server != id);
        lsp.pending.retain(|(server, _), _| *server != id);
        for (doc_id, doc) in &mut self.editor.docs {
            if doc.lsp.as_ref().is_some_and(|l| l.server == id.0) {
                doc.lsp = None;
                doc.diagnostics.clear();
                if !restart {
                    lsp.no_server.insert(*doc_id, doc.path.clone());
                }
            }
        }
        if restart {
            lsp.registry.forget_failures();
            lsp.no_server.clear();
        }
        let verb = if restart { "Restarted" } else { "Stopped" };
        self.editor
            .set_info(format!("{verb} the {language} language server"));
    }

    /// Bring every server up to date with the documents. See the module doc.
    pub(super) fn sync_lsp(&mut self) {
        let Some(lsp) = self.lsp.as_mut() else {
            self.editor.lsp_requests.clear();
            return;
        };
        self.editor.lsp_activity.starting = lsp.registry.any_starting();
        close_stale_docs(lsp, &mut self.editor);
        let ids: Vec<DocId> = self.editor.docs.keys().copied().collect();
        for id in &ids {
            sync_doc(lsp, &mut self.editor, *id);
        }
        self.send_lsp_requests();
        let Some(lsp) = self.lsp.as_mut() else { return };
        close_stale_docs(lsp, &mut self.editor);
    }
}

/// Send `didClose` for any open LSP document that was removed, unlinked,
/// or renamed to another URI. Detach renamed documents so the next step
/// attaches and opens them at their new URI.
fn close_stale_docs(lsp: &mut LspState, editor: &mut Editor) {
    let stale: Vec<DocId> = lsp
        .open
        .iter()
        .filter(|(id, (_, open_uri))| {
            current_doc_uri(editor, **id).as_deref() != Some(open_uri.as_str())
        })
        .map(|(id, _)| *id)
        .collect();
    for id in stale {
        if let Some((server, uri)) = lsp.open.remove(&id) {
            lsp.registry.notify(
                server,
                "textDocument/didClose",
                obj! { "textDocument" => doc_id(&uri) },
            );
        }
        lsp.no_server.remove(&id);
        if let Some(doc) = editor.docs.get_mut(&id) {
            doc.lsp = None;
            doc.diagnostics.clear();
        }
    }
    lsp.no_server.retain(|id, _| editor.docs.contains_key(id));
}

fn current_doc_uri(editor: &Editor, id: DocId) -> Option<String> {
    let path = editor.docs.get(&id)?.path.as_deref()?;
    let abs = std::path::absolute(path).ok()?;
    Some(path_to_uri(&abs))
}

/// The position encoding of server `id`.
pub fn encoding(registry: &Registry, id: ServerId) -> Encoding {
    registry
        .server(id)
        .map_or_else(Encoding::default, |s| s.encoding)
}

/// Sync one document. See the module doc.
fn sync_doc(lsp: &mut LspState, editor: &mut Editor, id: DocId) {
    if editor.docs.get(&id).is_some_and(|d| d.lsp.is_none()) {
        attach_doc(lsp, editor, id);
    }
    let Some(doc) = editor.docs.get_mut(&id) else {
        return;
    };
    let Some(state) = doc.lsp.as_ref() else {
        return;
    };
    let server = ServerId(state.server);
    let Some(info) = lsp.registry.server(server).filter(|s| s.ready && s.alive) else {
        return;
    };
    let enc = info.encoding;
    let Some(path) = doc
        .path
        .as_deref()
        .and_then(|p| std::path::absolute(p).ok())
    else {
        return;
    };
    let uri = path_to_uri(&path);
    if doc.lsp.as_ref().is_some_and(|s| s.version == 0) {
        open_doc(lsp, doc, server, &path, &uri);
    }
    send_changes(lsp, doc, server, &uri, enc);
}

/// `didOpen` for `doc`, with version 1. Changes before it are in its text.
fn open_doc(lsp: &mut LspState, doc: &mut Document, server: ServerId, path: &Path, uri: &str) {
    let language = language_for(path, &first_line(&doc.text)).unwrap_or("plaintext");
    let Some(state) = doc.lsp.as_mut() else {
        return;
    };
    state.version = 1;
    state.changes.clear();
    let item = text_document_item(uri, language, 1, &doc.text);
    lsp.registry.notify(
        server,
        "textDocument/didOpen",
        obj! { "textDocument" => item },
    );
    lsp.open.insert(doc.id, (server, uri.to_string()));
}

/// `didChange` with the recorded changes, then `didSave` after a save.
fn send_changes(
    lsp: &mut LspState,
    doc: &mut Document,
    server: ServerId,
    uri: &str,
    enc: Encoding,
) {
    let Some(state) = doc.lsp.as_mut() else {
        return;
    };
    if !state.changes.is_empty() {
        state.version += 1;
        let changes = content_changes(&std::mem::take(&mut state.changes), &doc.text, enc);
        let text_doc = obj! { "uri" => uri, "version" => state.version };
        let params = obj! { "textDocument" => text_doc, "contentChanges" => changes };
        lsp.registry
            .notify(server, "textDocument/didChange", params);
    }
    if std::mem::take(&mut state.saved) {
        lsp.registry.notify(
            server,
            "textDocument/didSave",
            obj! { "textDocument" => doc_id(uri) },
        );
    }
}

/// Give document `id` a server, or mark it in `no_server`. Only a
/// document with a path needs its root: for a document with no stored
/// root, the walk reads the file system.
fn attach_doc(lsp: &mut LspState, editor: &mut Editor, id: DocId) {
    let Some(doc) = editor.docs.get(&id) else {
        return;
    };
    if lsp.no_server.get(&id) == Some(&doc.path) {
        return;
    }
    let path = doc.path.clone();
    let root = path.is_some().then(|| editor.root_of(doc));
    let attached = root.and_then(|root| attach(lsp, path.as_deref(), &root, &doc.text));
    match (attached, editor.docs.get_mut(&id)) {
        (Some(server), Some(doc)) => {
            lsp.no_server.remove(&id);
            doc.lsp = Some(DocLsp {
                server,
                ..DocLsp::default()
            });
        }
        _ => {
            lsp.no_server.insert(id, path);
        }
    }
}

/// Start or find the server for a document at `path` with the project
/// root `root`. Return its id.
fn attach(lsp: &mut LspState, path: Option<&Path>, root: &Path, text: &ropey::Rope) -> Option<u32> {
    let path = std::path::absolute(path?).ok()?;
    let language = language_for(&path, &first_line(text))?;
    lsp.registry
        .ensure_for(language, &path, root)
        .map(|id| id.0)
}

fn first_line(text: &ropey::Rope) -> String {
    text.lines()
        .next()
        .map_or_else(String::new, |l| l.to_string())
}

/// The `contentChanges` of a `didChange`: the edits of each changeset in
/// order, or the whole text if a change has no changeset.
fn content_changes(changes: &[LspChange], text: &ropey::Rope, enc: Encoding) -> Vec<Json> {
    if changes.iter().any(|c| matches!(c, LspChange::Full)) {
        return vec![obj! { "text" => text.to_string() }];
    }
    let edits = changes.iter().flat_map(|change| match change {
        LspChange::Edit(cs, old) => changeset_to_lsp_edits(cs, old, enc),
        LspChange::Full => Vec::new(),
    });
    edits.collect()
}

/// The last line of the log of the server for `language`, which often
/// says why it exited.
fn last_log_line(language: &str) -> Option<String> {
    let text = std::fs::read_to_string(log_path(language)?).ok()?;
    let line = text.lines().rev().find(|l| !l.trim().is_empty())?;
    Some(line.trim().chars().take(200).collect())
}
