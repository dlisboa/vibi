//! One connection to a language server: a writer thread, a reader thread
//! and the child process.
//!
//! ```text
//!            Client::send ──mpsc──▶ writer thread ──stdin──▶ server
//!  App ◀──Event::Lsp── reader thread ◀──stdout── server
//! ```
//!
//! The reader thread sends each message as `Event::Lsp(id,
//! LspEvent::Message)` to the main loop. At the end of the stream (the
//! server exited or crashed) it sends `LspEvent::Exited`. The threads hold
//! no editor state, so the main thread never waits for a server.

use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;

use super::json::Json;
use super::protocol::{notification, request};
use super::transport::{read_message, write_message};
use crate::config::lsp::ServerSpec;
use crate::event::Event;

/// The id of a running server in the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ServerId(pub u32);

/// What the reader thread of a server reports.
#[derive(Debug, Clone, PartialEq)]
pub enum LspEvent {
    /// A message from the server.
    Message(Json),
    /// The stream ended: the server exited or crashed. The text says why.
    Exited(String),
}

/// The streams of a started server, and its process if it is one.
pub struct Connection {
    /// The server's output.
    pub reader: Box<dyn Read + Send>,
    /// The server's input.
    pub writer: Box<dyn Write + Send>,
    /// The process, killed when the client drops.
    pub child: Option<Child>,
}

/// Start a server for a spec in a root directory. The app uses
/// `process_spawner`; tests use `testing::fake_lsp`.
pub type Spawner = Arc<dyn Fn(&ServerSpec, &Path) -> io::Result<Connection> + Send + Sync>;

/// The spawner that runs the spec's command in the root directory. The
/// server's stderr goes to `log_path(spec.name())`.
pub fn process_spawner() -> Spawner {
    Arc::new(|spec: &ServerSpec, root: &Path| {
        let program = find_program(spec.program())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not on PATH"))?;
        let stderr = log_file(spec.name());
        let mut child = Command::new(program)
            .args(&spec.command[1..])
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr.map_or_else(|_| Stdio::null(), Stdio::from))
            .spawn()?;
        let reader = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("no stdout"))?;
        let writer = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("no stdin"))?;
        Ok(Connection {
            reader: Box::new(reader),
            writer: Box::new(writer),
            child: Some(child),
        })
    })
}

/// The full path of `program`: as given if it has a `/`, else the first
/// executable file of that name in a `PATH` directory.
pub fn find_program(program: &str) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let is_exec = |p: &Path| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if program.contains('/') {
        return Some(Path::new(program).to_path_buf()).filter(|p| is_exec(p));
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|p| is_exec(p))
}

/// The log file of the server named `name`:
/// `~/Library/Logs/vibi/lsp-<name>.log`.
pub fn log_path(name: &str) -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(Path::new(&home).join(format!("Library/Logs/vibi/lsp-{name}.log")))
}

fn log_file(name: &str) -> io::Result<std::fs::File> {
    let path = log_path(name).ok_or_else(|| io::Error::other("no HOME"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
}

/// A connection to one server.
pub struct Client {
    id: ServerId,
    tx: Sender<Json>,
    next_id: u64,
    child: Option<Child>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("id", &self.id)
            .field("next_id", &self.next_id)
            .field("child", &self.child.as_ref().map(Child::id))
            .finish_non_exhaustive()
    }
}

impl Client {
    /// Start the threads for `conn`. Messages go to `events`.
    pub fn start(id: ServerId, conn: Connection, events: Sender<Event>) -> Self {
        let (tx, rx) = mpsc::channel::<Json>();
        let mut writer = conn.writer;
        thread::spawn(move || {
            for msg in rx {
                if write_message(&mut writer, &msg).is_err() {
                    break;
                }
            }
        });
        let reader = conn.reader;
        thread::spawn(move || read_loop(id, reader, &events));
        Self {
            id,
            tx,
            next_id: 1,
            child: conn.child,
        }
    }

    /// Send a request. Return its id.
    pub fn request(&mut self, method: &str, params: Json) -> u64 {
        let id = self.request_id();
        self.send(request(id, method, params));
        id
    }

    /// Take the next request id, for a request that is sent later.
    pub fn request_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Send a notification.
    pub fn notify(&self, method: &str, params: Json) {
        self.send(notification(method, params));
    }

    /// Send a message as it is. A closed writer drops it: the reader thread
    /// reports the exit.
    pub fn send(&self, msg: Json) {
        let _ = self.tx.send(msg);
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Read messages until the stream ends, and send each to the main loop.
fn read_loop(id: ServerId, reader: Box<dyn Read + Send>, events: &Sender<Event>) {
    let mut reader = BufReader::new(reader);
    loop {
        let event = match read_message(&mut reader) {
            Ok(msg) => LspEvent::Message(msg),
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => LspEvent::Exited("exited".into()),
            Err(e) => LspEvent::Exited(e.to_string()),
        };
        let done = matches!(event, LspEvent::Exited(_));
        if events.send(Event::Lsp(id, event)).is_err() || done {
            return;
        }
    }
}
