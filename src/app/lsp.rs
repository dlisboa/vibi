//! The app side of the LSP client: route server events, and keep all
//! attached servers in sync with the documents.
//!
//! `sync_lsp` runs after each event. For each document it compares the
//! editor state with what each attached server has seen:
//!
//! | Document state | Sent |
//! |---|---|
//! | has a path and a language, not yet checked | start matching servers (`Registry::ensure_for`) |
//! | server ready, not opened (`DocLsp::version == 0`) | `didOpen` with version 1 |
//! | `DocLsp::changes` not empty | one `didChange` in that server's encoding, version + 1 |
//! | `DocLsp::saved` | `didSave` |
//! | the document is gone | `didClose` to every server that had it open |
//!
//! Changes wait per server until that server is ready, so every position
//! uses the encoding that the server chose.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::mpsc::Sender;

use super::App;
use super::lsp_features::{CompletionSession, PendingBatch, PendingRequest};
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
    /// Multi-server requests waiting to merge replies (`lsp_features`).
    pub(super) batches: HashMap<u64, PendingBatch>,
    /// Next id for `batches`.
    pub(super) next_batch: u64,
    /// The `(doc, server)` pairs currently open on a server, and their URI.
    pub(super) open: HashMap<(DocId, ServerId), String>,
    /// Documents for which auto-attach already ran.
    checked: HashSet<DocId>,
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
            batches: HashMap::new(),
            next_batch: 1,
            open: HashMap::new(),
            checked: HashSet::new(),
            code_actions: Vec::new(),
            completion: None,
            completion_waiting: false,
        });
        self.sync_lsp();
    }

    /// Handle a message or the exit of server `id`.
    pub(super) fn on_lsp_event(&mut self, id: ServerId, event: LspEvent) {
        let incoming = match event {
            LspEvent::Message(msg) => {
                let Some(lsp) = self.lsp.as_mut() else { return };
                lsp.registry.on_message(id, &msg)
            }
            LspEvent::Exited(reason) => return self.handle_server_exit(id, reason),
        };
        match incoming {
            Some(Incoming::Response {
                id: request,
                result,
            }) => {
                let pending = self
                    .lsp
                    .as_mut()
                    .and_then(|lsp| lsp.pending.remove(&(id, request)));
                if let Some(pending) = pending {
                    self.on_reply(id, pending, result);
                }
            }
            Some(Incoming::Notification { method, params }) => {
                self.on_notification(id, &method, &params);
            }
            Some(Incoming::Initialized) | None => {}
        }
    }

    fn handle_server_exit(&mut self, id: ServerId, reason: String) {
        let exited = self.lsp.as_mut().and_then(|lsp| lsp.registry.on_exit(id));
        self.detach_server(id);
        if let Some(name) = exited {
            let detail = last_log_line(&name).unwrap_or(reason);
            self.editor
                .set_error(format!("The {name} language server exited: {detail}"));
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
            .find(|((_, server), u)| *server == id && *u == uri)
            .map(|((d, _), _)| *d)
        else {
            return;
        };
        let enc = encoding(&lsp.registry, id);
        if let Some(doc) = self.editor.docs.get_mut(&doc_id) {
            let diags = diagnostics_from(params, &doc.text, enc);
            doc.set_server_diagnostics(id.0, diags);
        }
    }

    /// `:lsp-log`, `:lsp-start`, `:lsp-restart`, `:lsp-stop` for the
    /// current buffer. Each accepts an optional server name.
    pub(super) fn run_lsp_action(&mut self, action: LspAction) {
        match action {
            LspAction::Log(name) => self.open_log(name.as_deref()),
            LspAction::Start(name) => self.start_servers(name.as_deref()),
            LspAction::Restart(name) => self.stop_or_restart(name.as_deref(), true),
            LspAction::Stop(name) => self.stop_or_restart(name.as_deref(), false),
        }
    }

    fn open_log(&mut self, name: Option<&str>) {
        let (target, others) = match name {
            Some(n) => (Some(n.to_string()), Vec::new()),
            None => self.default_log_target(),
        };
        let Some(path) = target.as_deref().and_then(log_path) else {
            return self.editor.set_error("No language server for this buffer");
        };
        match self.editor.with_jump(|ed| ed.open_unmodifiable(&path)) {
            Ok(mut message) => {
                if !others.is_empty() {
                    let _ = write!(
                        message,
                        " (other servers: {}; use :lsp-log <name>)",
                        others.join(", ")
                    );
                }
                self.editor.set_info(message);
            }
            Err(message) => self.editor.set_error(message),
        }
    }

    /// The first attached server name (plus any others), or the first
    /// configured server name for the buffer's language if none is attached.
    fn default_log_target(&self) -> (Option<String>, Vec<String>) {
        let mut names = self.attached_server_names();
        if !names.is_empty() {
            let first = names.remove(0);
            return (Some(first), names);
        }
        let doc = self.editor.current().1;
        let lang = doc
            .path
            .as_deref()
            .and_then(|p| language_for(p, &first_line(&doc.text)));
        let configured = lang.and_then(|l| {
            self.editor
                .config
                .lsp
                .servers
                .iter()
                .find(|s| s.languages.contains(&l))
                .map(|s| s.name().to_string())
        });
        (configured, Vec::new())
    }

    fn attached_server_names(&self) -> Vec<String> {
        let Some(lsp) = self.lsp.as_ref() else {
            return Vec::new();
        };
        self.editor
            .current()
            .1
            .lsp
            .iter()
            .filter_map(|l| lsp.registry.server(ServerId(l.server)))
            .map(|s| s.name.clone())
            .collect()
    }

    /// `:lsp-start [name]`: start servers for the current buffer.
    fn start_servers(&mut self, name: Option<&str>) {
        if let Some(target) = name {
            return self.start_named_server(target);
        }
        let doc_id = self.editor.current().1.id;
        let before: HashSet<u32> = self
            .editor
            .current()
            .1
            .lsp
            .iter()
            .map(|l| l.server)
            .collect();
        if let Some(lsp) = self.lsp.as_mut() {
            lsp.registry.forget_failures();
            lsp.checked.remove(&doc_id);
        }
        self.sync_lsp();
        let all = self.attached_server_names();
        if all.is_empty() {
            return self
                .editor
                .set_error("No language server for this buffer, or it did not start");
        }
        let added = self.new_server_names(&before);
        if added.is_empty() {
            self.editor.set_info(running_already_message(&all));
        } else {
            self.editor.set_info(action_message("Started", &added));
        }
    }

    fn start_named_server(&mut self, target: &str) {
        let doc_id = self.editor.current().1.id;
        let Some(spec) = self.find_spec_for_current(target) else {
            return self.editor.set_error(format!(
                "No language server named {target} is configured for this buffer"
            ));
        };
        if self.is_spec_attached(doc_id, spec) {
            return self
                .editor
                .set_info(format!("The {target} language server is running already"));
        }
        if let Some(lsp) = self.lsp.as_mut() {
            lsp.registry.forget_failures();
            attach_spec_to_doc(lsp, &mut self.editor, doc_id, spec);
        }
        self.sync_lsp();
        if self.is_spec_attached(doc_id, spec) {
            self.editor
                .set_info(format!("Started the {target} language server"));
        } else {
            self.editor
                .set_error(format!("Could not start the {target} language server"));
        }
    }

    fn find_spec_for_current(&self, target: &str) -> Option<usize> {
        let doc = self.editor.current().1;
        let lang = language_for(doc.path.as_deref()?, &first_line(&doc.text))?;
        let lsp = self.lsp.as_ref()?;
        lsp.registry.config().servers.iter().position(|s| {
            s.languages.contains(&lang) && (s.name() == target || s.program() == target)
        })
    }

    fn is_spec_attached(&self, doc_id: DocId, spec: usize) -> bool {
        let (Some(lsp), Some(doc)) = (self.lsp.as_ref(), self.editor.docs.get(&doc_id)) else {
            return false;
        };
        doc.lsp.iter().any(|l| {
            lsp.registry
                .server(ServerId(l.server))
                .is_some_and(|s| s.spec == spec && s.alive)
        })
    }

    fn new_server_names(&self, before: &HashSet<u32>) -> Vec<String> {
        let Some(lsp) = self.lsp.as_ref() else {
            return Vec::new();
        };
        self.editor
            .current()
            .1
            .lsp
            .iter()
            .filter(|l| !before.contains(&l.server))
            .filter_map(|l| lsp.registry.server(ServerId(l.server)))
            .map(|s| s.name.clone())
            .collect()
    }

    /// `:lsp-stop [name]` and `:lsp-restart [name]`.
    fn stop_or_restart(&mut self, name: Option<&str>, restart: bool) {
        let attached = self.attached_servers();
        if attached.is_empty() {
            let msg = if restart {
                "No language server is running for this buffer (:lsp-start starts one)"
            } else {
                "No language server is running for this buffer"
            };
            return self.editor.set_error(msg);
        }
        let targets = filter_targets(&attached, name);
        if targets.is_empty() {
            let running: Vec<&str> = attached.iter().map(|s| s.name.as_str()).collect();
            let wanted = name.unwrap_or("");
            return self.editor.set_error(format!(
                "No language server named {wanted} is running for this buffer (running: {})",
                running.join(", ")
            ));
        }
        self.apply_stop_or_restart(&targets, restart);
    }

    fn apply_stop_or_restart(&mut self, targets: &[AttachedServer], restart: bool) {
        let mut to_restart = Vec::new();
        let mut names = Vec::new();
        for target in targets {
            if let Some(lsp) = self.lsp.as_mut() {
                lsp.registry.stop(target.id);
            }
            let docs = self.detach_server(target.id);
            to_restart.push((target.spec, docs));
            names.push(target.name.clone());
        }
        if restart && let Some(lsp) = self.lsp.as_mut() {
            lsp.registry.forget_failures();
            for (spec, docs) in to_restart {
                for doc_id in docs {
                    attach_spec_to_doc(lsp, &mut self.editor, doc_id, spec);
                }
            }
        }
        let verb = if restart { "Restarted" } else { "Stopped" };
        self.editor.set_info(action_message(verb, &names));
    }

    fn attached_servers(&self) -> Vec<AttachedServer> {
        let Some(lsp) = self.lsp.as_ref() else {
            return Vec::new();
        };
        let specs = &lsp.registry.config().servers;
        self.editor
            .current()
            .1
            .lsp
            .iter()
            .filter_map(|l| {
                let server = lsp.registry.server(ServerId(l.server))?;
                let program = specs.get(server.spec).map_or("", |s| s.program());
                Some(AttachedServer {
                    id: server.id,
                    spec: server.spec,
                    name: server.name.clone(),
                    program: program.to_string(),
                })
            })
            .collect()
    }

    /// Detach `id` from all documents, clear its diagnostics, progress
    /// tokens, open map entries and pending requests. Return affected docs.
    fn detach_server(&mut self, id: ServerId) -> Vec<DocId> {
        let prefix = format!("{}:", id.0);
        self.editor
            .lsp_activity
            .tokens
            .retain(|t| !t.starts_with(&prefix));
        let mut lost_batches = Vec::new();
        if let Some(lsp) = self.lsp.as_mut() {
            lsp.open.retain(|(_, server), _| *server != id);
            lsp.pending.retain(|&(server, _), req| {
                if server != id {
                    return true;
                }
                if let Some(batch_id) = req.batch_id() {
                    lost_batches.push(batch_id);
                }
                false
            });
        }
        let mut affected = Vec::new();
        for (&doc_id, doc) in &mut self.editor.docs {
            if doc.lsp.iter().any(|l| l.server == id.0) {
                affected.push(doc_id);
                doc.lsp.retain(|l| l.server != id.0);
            }
            doc.clear_server_diagnostics(id.0);
        }
        for batch_id in lost_batches {
            self.on_batch_server_lost(batch_id);
        }
        affected
    }

    /// Bring every server up to date with the documents. See the module doc.
    pub(super) fn sync_lsp(&mut self) {
        let Some(lsp) = self.lsp.as_mut() else {
            self.editor.lsp_requests.clear();
            return;
        };
        self.editor.lsp_activity.starting = lsp.registry.any_starting();
        let ids: Vec<DocId> = self.editor.docs.keys().copied().collect();
        for id in &ids {
            sync_doc(lsp, &mut self.editor, *id);
        }
        self.send_lsp_requests();
        self.close_deleted_docs();
    }

    fn close_deleted_docs(&mut self) {
        let Some(lsp) = self.lsp.as_mut() else { return };
        let ids: HashSet<DocId> = self.editor.docs.keys().copied().collect();
        lsp.checked.retain(|d| ids.contains(d));
        let closed: Vec<(DocId, ServerId)> = lsp
            .open
            .keys()
            .filter(|(d, _)| !ids.contains(d))
            .copied()
            .collect();
        for (doc, server) in closed {
            if let Some(uri) = lsp.open.remove(&(doc, server)) {
                lsp.registry.notify(
                    server,
                    "textDocument/didClose",
                    obj! { "textDocument" => doc_id(&uri) },
                );
            }
        }
    }
}

struct AttachedServer {
    id: ServerId,
    spec: usize,
    name: String,
    program: String,
}

fn filter_targets(attached: &[AttachedServer], name: Option<&str>) -> Vec<AttachedServer> {
    attached
        .iter()
        .filter(|s| name.is_none_or(|n| s.name == n || s.program == n))
        .map(|s| AttachedServer {
            id: s.id,
            spec: s.spec,
            name: s.name.clone(),
            program: s.program.clone(),
        })
        .collect()
}

fn action_message(verb: &str, names: &[String]) -> String {
    match names {
        [one] => format!("{verb} the {one} language server"),
        many => format!("{verb} language servers: {}", many.join(", ")),
    }
}

fn running_already_message(names: &[String]) -> String {
    match names {
        [one] => format!("The {one} language server is running already"),
        many => format!("Language servers running already: {}", many.join(", ")),
    }
}

/// The position encoding of server `id`.
pub fn encoding(registry: &Registry, id: ServerId) -> Encoding {
    registry
        .server(id)
        .map_or_else(Encoding::default, |s| s.encoding)
}

/// Sync one document across all its attached servers. See the module doc.
fn sync_doc(lsp: &mut LspState, editor: &mut Editor, id: DocId) {
    if !lsp.checked.contains(&id) {
        attach_doc(lsp, editor, id);
    }
    let Some(doc) = editor.docs.get_mut(&id) else {
        return;
    };
    if doc.lsp.is_empty() {
        return;
    }
    let Some(path) = doc
        .path
        .as_deref()
        .and_then(|p| std::path::absolute(p).ok())
    else {
        return;
    };
    let uri = path_to_uri(&path);
    let language = language_for(&path, &first_line(&doc.text)).unwrap_or("plaintext");
    for i in 0..doc.lsp.len() {
        let server = ServerId(doc.lsp[i].server);
        let Some(info) = lsp.registry.server(server).filter(|s| s.ready && s.alive) else {
            continue;
        };
        let enc = info.encoding;
        if doc.lsp[i].version == 0 {
            open_doc_on(lsp, doc, i, server, language, &uri);
        }
        send_changes_on(lsp, doc, i, server, &uri, enc);
    }
}

/// `didOpen` for `doc` on `server` at `doc.lsp[idx]`, with version 1.
fn open_doc_on(
    lsp: &mut LspState,
    doc: &mut Document,
    idx: usize,
    server: ServerId,
    language: &str,
    uri: &str,
) {
    let state = &mut doc.lsp[idx];
    state.version = 1;
    state.changes.clear();
    state.saved = false;
    let item = text_document_item(uri, language, 1, &doc.text);
    lsp.registry.notify(
        server,
        "textDocument/didOpen",
        obj! { "textDocument" => item },
    );
    lsp.open.insert((doc.id, server), uri.to_string());
}

/// `didChange` with the recorded changes, then `didSave` after a save.
fn send_changes_on(
    lsp: &mut LspState,
    doc: &mut Document,
    idx: usize,
    server: ServerId,
    uri: &str,
    enc: Encoding,
) {
    let state = &mut doc.lsp[idx];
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

/// Attach all matching servers to document `id`, and mark `id` checked.
fn attach_doc(lsp: &mut LspState, editor: &mut Editor, id: DocId) {
    let Some(doc) = editor.docs.get(&id) else {
        return;
    };
    let Some(path) = doc.path.as_deref() else {
        return;
    };
    let root = editor.root_of(doc);
    let servers = attach_all(lsp, path, &root, &doc.text);
    lsp.checked.insert(id);
    if let Some(doc) = editor.docs.get_mut(&id) {
        add_servers_to_doc(&lsp.registry, doc, &servers);
    }
}

/// Attach one specific server spec to document `id`.
fn attach_spec_to_doc(lsp: &mut LspState, editor: &mut Editor, id: DocId, spec: usize) {
    let Some(doc) = editor.docs.get(&id) else {
        return;
    };
    let Some(path) = doc
        .path
        .as_deref()
        .and_then(|p| std::path::absolute(p).ok())
    else {
        return;
    };
    let root = editor.root_of(doc);
    if let Some(server) = lsp.registry.ensure_spec(spec, &path, &root)
        && let Some(doc) = editor.docs.get_mut(&id)
    {
        add_servers_to_doc(&lsp.registry, doc, &[server]);
    }
}

fn add_servers_to_doc(registry: &Registry, doc: &mut Document, servers: &[ServerId]) {
    for &server in servers {
        if !doc.lsp.iter().any(|l| l.server == server.0) {
            doc.lsp.push(DocLsp {
                server: server.0,
                ..DocLsp::default()
            });
        }
    }
    doc.lsp.sort_by_key(|l| {
        registry
            .server(ServerId(l.server))
            .map_or(usize::MAX, |s| s.spec)
    });
}

/// Start or find all servers for a document at `path` in `root`.
fn attach_all(lsp: &mut LspState, path: &Path, root: &Path, text: &ropey::Rope) -> Vec<ServerId> {
    let Ok(path) = std::path::absolute(path) else {
        return Vec::new();
    };
    let Some(language) = language_for(&path, &first_line(text)) else {
        return Vec::new();
    };
    lsp.registry.ensure_for(language, &path, root)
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

/// The last line of the log of the server named `name`, which often
/// says why it exited.
fn last_log_line(name: &str) -> Option<String> {
    let text = std::fs::read_to_string(log_path(name)?).ok()?;
    let line = text.lines().rev().find(|l| !l.trim().is_empty())?;
    Some(line.trim().chars().take(200).collect())
}
