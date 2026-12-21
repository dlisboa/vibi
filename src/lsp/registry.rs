//! The running language servers: at most one per `(spec, root)`.
//!
//! `ensure_for` finds all servers for a file, and starts them if needed:
//!
//! 1. Take every `ServerSpec` for the language in `LspConfig::servers`
//!    order. At most one spec per `fallback_group` attaches; specs with
//!    `fallback_group == None` all attach concurrently.
//! 2. Find the root with `server_root`. Usually it is the project root of
//!    the document (`editor::root`), so all files of one project share
//!    one server. A monorepo is the exception: if no marker of the spec
//!    (`Cargo.toml`, `Gemfile` …, but not `.git`) is directly in the
//!    project root, the root is the nearest directory above the file with
//!    a marker, else the file's directory. The nearest marker also wins
//!    for a file outside the project root.
//! 3. Start the client and send `initialize`.
//!
//! Until the reply to `initialize` arrives, the server is not `ready`:
//! messages wait in its queue. The reply sets the capabilities and the
//! position encoding; `on_message` then sends `initialized` and the queue.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use super::client::{Client, ServerId, Spawner, find_program};
use super::json::Json;
use super::position::Encoding;
use super::protocol::{initialize_params, notification, request, response};
use crate::config::lsp::LspConfig;
use crate::event::Event;

/// One running server.
#[derive(Debug)]
pub struct Server {
    /// The id.
    pub id: ServerId,
    /// The index of its spec in `LspConfig::servers`.
    pub spec: usize,
    /// The short name of the server (`ServerSpec::name`), for logs and
    /// messages.
    pub name: String,
    /// The first language of the spec.
    pub language: &'static str,
    /// The project root.
    pub root: PathBuf,
    /// True after the reply to `initialize`.
    pub ready: bool,
    /// False after the server exited or was stopped.
    pub alive: bool,
    /// `result.capabilities` of `initialize`.
    pub capabilities: Json,
    /// The position encoding that the server chose.
    pub encoding: Encoding,
    client: Client,
    init_id: u64,
    queue: Vec<Json>,
}

/// A message from a server, after the registry handled the handshake.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    /// The handshake is done. The app opens the documents now.
    Initialized,
    /// A reply to a request of vibi.
    Response {
        /// The request id.
        id: u64,
        /// `result`, or `error` as `Err`.
        result: Result<Json, Json>,
    },
    /// A notification, for example `textDocument/publishDiagnostics`.
    Notification {
        /// The method.
        method: String,
        /// The params.
        params: Json,
    },
}

/// All running servers.
pub struct Registry {
    config: LspConfig,
    spawner: Spawner,
    events: Sender<Event>,
    servers: Vec<Server>,
    failed: HashSet<(usize, PathBuf)>,
    next_id: u32,
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registry")
            .field("servers", &self.servers)
            .finish_non_exhaustive()
    }
}

impl Registry {
    /// A registry that starts servers with `spawner` and sends their
    /// messages to `events`.
    pub fn new(config: LspConfig, spawner: Spawner, events: Sender<Event>) -> Self {
        Self {
            config,
            spawner,
            events,
            servers: Vec::new(),
            failed: HashSet::new(),
            next_id: 1,
        }
    }

    /// The server configuration.
    pub fn config(&self) -> &LspConfig {
        &self.config
    }

    /// True if a server has started and has not answered `initialize` yet.
    pub fn any_starting(&self) -> bool {
        self.servers.iter().any(|s| s.alive && !s.ready)
    }

    /// True if ready, alive server `id` advertises `capability`.
    pub fn supports(&self, id: ServerId, capability: &str) -> bool {
        self.server(id)
            .filter(|s| s.ready && s.alive)
            .and_then(|s| s.capabilities.get(capability))
            .is_some_and(|v| !matches!(v, Json::Null | Json::Bool(false)))
    }

    /// All servers for a file of `language` at `path` (absolute) in the
    /// project `project_root`, started if needed, in `LspConfig::servers`
    /// order. At most one server attaches per `fallback_group`.
    pub fn ensure_for(
        &mut self,
        language: &str,
        path: &Path,
        project_root: &Path,
    ) -> Vec<ServerId> {
        let specs: Vec<usize> = (0..self.config.servers.len())
            .filter(|&i| self.config.servers[i].languages.contains(&language))
            .collect();
        let mut attached = Vec::new();
        let mut groups: HashSet<&'static str> = HashSet::new();
        for spec in specs {
            let group = self.config.servers[spec].fallback_group;
            if group.is_some_and(|g| groups.contains(g)) {
                continue;
            }
            if let Some(id) = self.ensure_spec(spec, path, project_root) {
                if !attached.contains(&id) {
                    attached.push(id);
                }
                if let Some(g) = group {
                    groups.insert(g);
                }
            }
        }
        attached
    }

    /// Find or start the server for `spec` on `path` in `project_root`.
    pub fn ensure_spec(
        &mut self,
        spec: usize,
        path: &Path,
        project_root: &Path,
    ) -> Option<ServerId> {
        let root = server_root(&self.config.servers[spec].roots, path, project_root);
        if let Some(s) = self
            .servers
            .iter()
            .find(|s| s.spec == spec && s.root == root && s.alive)
        {
            return Some(s.id);
        }
        if self.failed.contains(&(spec, root.clone())) {
            return None;
        }
        if let Some(id) = self.start(spec, &root) {
            return Some(id);
        }
        self.failed.insert((spec, root));
        None
    }

    /// Start the server of `spec` in `root` and send `initialize`.
    fn start(&mut self, spec: usize, root: &Path) -> Option<ServerId> {
        let server_spec = &self.config.servers[spec];
        let conn = (self.spawner)(server_spec, root).ok()?;
        if crate::startup::is_on() {
            crate::startup::mark(&format!("lsp: spawned {}", server_spec.command.join(" ")));
        }
        let id = ServerId(self.next_id);
        self.next_id += 1;
        let mut client = Client::start(id, conn, self.events.clone());
        let params = initialize_params(root, server_spec.init_options.as_ref());
        let init_id = client.request("initialize", params);
        self.servers.push(Server {
            id,
            spec,
            name: server_spec.name().to_string(),
            language: server_spec.languages.first().copied().unwrap_or(""),
            root: root.to_path_buf(),
            ready: false,
            alive: true,
            capabilities: Json::Null,
            encoding: Encoding::default(),
            client,
            init_id,
            queue: Vec::new(),
        });
        Some(id)
    }

    /// The server with `id`.
    pub fn server(&self, id: ServerId) -> Option<&Server> {
        self.servers.iter().find(|s| s.id == id)
    }

    fn server_mut(&mut self, id: ServerId) -> Option<&mut Server> {
        self.servers.iter_mut().find(|s| s.id == id)
    }

    /// All servers, also the stopped ones.
    pub fn servers(&self) -> &[Server] {
        &self.servers
    }

    /// Send a notification, or queue it until the server is ready.
    pub fn notify(&mut self, id: ServerId, method: &str, params: Json) {
        if let Some(server) = self.server_mut(id) {
            server.send(notification(method, params));
        }
    }

    /// Send a request, or queue it. Return its id.
    pub fn request(&mut self, id: ServerId, method: &str, params: Json) -> Option<u64> {
        let server = self.server_mut(id).filter(|s| s.alive)?;
        let request_id = server.client.request_id();
        server.send(request(request_id, method, params));
        Some(request_id)
    }

    /// Handle a message from server `id`: finish the handshake, answer
    /// requests of the server, and return the rest.
    pub fn on_message(&mut self, id: ServerId, msg: &Json) -> Option<Incoming> {
        let server = self.server_mut(id)?;
        let method = msg.get("method").and_then(Json::as_str).map(str::to_string);
        match (msg.get("id"), method) {
            (Some(req_id), Some(method)) => {
                let result = server_request_result(&method, msg.get("params"));
                server.client.send(response(req_id, result));
                None
            }
            (None, Some(method)) => {
                let params = msg.get("params").cloned().unwrap_or(Json::Null);
                Some(Incoming::Notification { method, params })
            }
            (Some(req_id), None) => server.on_response(req_id.as_u64()?, msg),
            (None, None) => None,
        }
    }

    /// Mark server `id` as stopped. Return its short name.
    pub fn on_exit(&mut self, id: ServerId) -> Option<String> {
        let server = self.server_mut(id)?;
        let was_alive = std::mem::replace(&mut server.alive, false);
        was_alive.then(|| server.name.clone())
    }

    /// Stop server `id`: send `shutdown` and `exit`, then forget it.
    pub fn stop(&mut self, id: ServerId) {
        if let Some(server) = self.server_mut(id) {
            server.client.request("shutdown", Json::Null);
            server.client.notify("exit", Json::Null);
            server.alive = false;
        }
        self.servers.retain(|s| s.id != id);
    }

    /// Allow `ensure_for` to try the servers that failed to start again.
    pub fn forget_failures(&mut self) {
        self.failed.clear();
    }
}

impl Server {
    /// Send now if ready, else queue.
    fn send(&mut self, msg: Json) {
        if self.ready {
            self.client.send(msg);
        } else {
            self.queue.push(msg);
        }
    }

    /// A reply: the handshake, or a reply for the app.
    fn on_response(&mut self, id: u64, msg: &Json) -> Option<Incoming> {
        let result = match msg.get("error") {
            Some(error) => Err(error.clone()),
            None => Ok(msg.get("result").cloned().unwrap_or(Json::Null)),
        };
        if id != self.init_id {
            return Some(Incoming::Response { id, result });
        }
        let result = result.ok()?;
        self.capabilities = result.get("capabilities").cloned().unwrap_or(Json::Null);
        let name = self
            .capabilities
            .get("positionEncoding")
            .and_then(Json::as_str);
        self.encoding = Encoding::from_name(name);
        self.ready = true;
        crate::startup::mark("lsp: server initialized");
        self.client.notify("initialized", crate::obj! {});
        for queued in std::mem::take(&mut self.queue) {
            self.client.send(queued);
        }
        Some(Incoming::Initialized)
    }
}

/// The answer to a request from the server. vibi has no settings for
/// servers, so `workspace/configuration` gets `null` for each item.
fn server_request_result(method: &str, params: Option<&Json>) -> Json {
    match method {
        "workspace/configuration" => {
            let items = params.and_then(|p| p.get("items")).and_then(Json::as_arr);
            Json::Arr(vec![Json::Null; items.map_or(0, <[Json]>::len)])
        }
        _ => Json::Null,
    }
}

/// The nearest directory above `path` that holds one of `markers`, else
/// the directory of `path`.
pub fn find_root(path: &Path, markers: &[&str]) -> PathBuf {
    let start = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    start
        .ancestors()
        .find(|dir| markers.iter().any(|m| dir.join(m).exists()))
        .unwrap_or(start)
        .to_path_buf()
}

/// The root of a server with the root `markers` for the file `path` in
/// the project `project_root`. See the module doc. `.git` in `markers`
/// does not count for the test of the project root.
pub fn server_root(markers: &[&str], path: &Path, project_root: &Path) -> PathBuf {
    let mut own = markers.iter().filter(|m| **m != ".git").peekable();
    let has_own = own.peek().is_some();
    let in_root = own.any(|m| project_root.join(m).exists());
    if path.starts_with(project_root) && (in_root || !has_own) {
        project_root.to_path_buf()
    } else {
        find_root(path, markers)
    }
}

/// The `vibi --health` report: each server, whether its program is on
/// `PATH`, and its root for `cwd`, whose project root is `project_root`.
pub fn health(config: &LspConfig, cwd: &Path, project_root: &Path) -> String {
    let mut out = format!("Language servers (cwd {}):\n", cwd.display());
    for spec in &config.servers {
        let found = find_program(spec.program());
        let status = found.map_or_else(
            || "not found".to_string(),
            |p| format!("found, {}", p.display()),
        );
        let root = server_root(&spec.roots, cwd, project_root);
        let _ = writeln!(
            out,
            "\n  {}\n    status:    {status}",
            spec.command.join(" ")
        );
        let _ = writeln!(out, "    languages: {}", spec.languages.join(", "));
        if let Some(group) = spec.fallback_group {
            let _ = writeln!(out, "    fallback:  {group}");
        }
        let _ = writeln!(out, "    root:      {}", root.display());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_is_nearest_marker() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(find_root(&here.join("src/main.rs"), &["Cargo.toml"]), here);
        assert_eq!(
            find_root(&here.join("src/main.rs"), &["no-such-marker"]),
            here.join("src")
        );
    }
}
