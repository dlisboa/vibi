//! A fake language server for tests. It runs in a thread of the test
//! process and talks over two `std::io::pipe`s, so tests need no server
//! program.
//!
//! ```ignore
//! let fake = FakeLsp::new();
//! fake.on("textDocument/hover", |_| obj! { "contents" => "fn main()" });
//! let mut h = Harness::with_lsp(fake.spawner());
//! ```
//!
//! The fake logs each message it gets (`received`, `methods`). It answers
//! `initialize` with `positionEncoding: utf-32` and incremental sync, a
//! method set with `on` with that result, and any other request with
//! `null`. `send` sends a message from the server; `crash` closes its
//! output, as a crash does.

use std::collections::HashMap;
use std::io::{BufReader, PipeWriter, pipe};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use crate::lsp::client::{Connection, Spawner};
use crate::lsp::json::Json;
use crate::lsp::protocol::response;
use crate::lsp::transport::{read_message, write_message};
use crate::obj;

/// The result of a request, made from its params.
type Answer = Box<dyn Fn(&Json) -> Json + Send>;

#[derive(Default)]
struct Inner {
    log: Mutex<Vec<Json>>,
    out: Mutex<Option<PipeWriter>>,
    answers: Mutex<HashMap<String, Answer>>,
}

/// A fake server. Clones share the same server.
#[derive(Clone, Default)]
pub struct FakeLsp {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for FakeLsp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeLsp").finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakeLsp {
    /// A fake with the default answers.
    pub fn new() -> Self {
        Self::default()
    }

    /// Answer requests of `method` with `answer(params)`.
    pub fn on(&self, method: &str, answer: impl Fn(&Json) -> Json + Send + 'static) {
        lock(&self.inner.answers).insert(method.to_string(), Box::new(answer));
    }

    /// Open one connection to this fake server.
    ///
    /// # Errors
    ///
    /// Returns an I/O error if creating the pipes fails.
    pub fn connect(&self) -> std::io::Result<Connection> {
        let (server_reader, client_writer) = pipe()?;
        let (client_reader, server_writer) = pipe()?;
        *lock(&self.inner.out) = Some(server_writer);
        let fake = self.clone();
        thread::spawn(move || fake.serve(server_reader));
        Ok(Connection {
            reader: Box::new(client_reader),
            writer: Box::new(client_writer),
            child: None,
        })
    }

    /// A spawner that connects the client to this fake.
    pub fn spawner(&self) -> Spawner {
        let fake = self.clone();
        Arc::new(move |_spec, _root| fake.connect())
    }

    /// Read and answer messages until `exit` or the end of the input.
    fn serve(&self, input: std::io::PipeReader) {
        let mut input = BufReader::new(input);
        while let Ok(msg) = read_message(&mut input) {
            lock(&self.inner.log).push(msg.clone());
            let method = msg
                .get("method")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            if method == "exit" {
                return;
            }
            if let Some(id) = msg.get("id") {
                let params = msg.get("params").cloned().unwrap_or(Json::Null);
                let result = self.answer(&method, &params);
                self.send(&response(id, result));
            }
        }
    }

    fn answer(&self, method: &str, params: &Json) -> Json {
        if let Some(answer) = lock(&self.inner.answers).get(method) {
            return answer(params);
        }
        match method {
            "initialize" => obj! {
                "capabilities" => obj! {
                    "positionEncoding" => "utf-32",
                    "textDocumentSync" => 2,
                    "definitionProvider" => true,
                    "declarationProvider" => true,
                    "typeDefinitionProvider" => true,
                    "implementationProvider" => true,
                    "referencesProvider" => true,
                    "hoverProvider" => true,
                    "renameProvider" => true,
                    "codeActionProvider" => true,
                    "documentFormattingProvider" => true,
                    "completionProvider" => obj! {},
                    "signatureHelpProvider" => obj! {},
                    "documentSymbolProvider" => true,
                },
            },
            _ => Json::Null,
        }
    }

    /// Send `msg` from the server to the client.
    pub fn send(&self, msg: &Json) {
        if let Some(out) = lock(&self.inner.out).as_mut() {
            let _ = write_message(out, msg);
        }
    }

    /// Close the server's output. The client sees the end of the stream.
    pub fn crash(&self) {
        lock(&self.inner.out).take();
    }

    /// All messages the server got, in order.
    pub fn received(&self) -> Vec<Json> {
        lock(&self.inner.log).clone()
    }

    /// The method of each message the server got.
    pub fn methods(&self) -> Vec<String> {
        let log = lock(&self.inner.log);
        log.iter()
            .filter_map(|m| m.get("method")?.as_str().map(str::to_string))
            .collect()
    }

    /// The messages of `method`.
    pub fn messages(&self, method: &str) -> Vec<Json> {
        let log = lock(&self.inner.log);
        let is = |m: &&Json| m.get("method").and_then(Json::as_str) == Some(method);
        log.iter().filter(is).cloned().collect()
    }

    /// How many messages of `method` the server got.
    pub fn count(&self, method: &str) -> usize {
        self.messages(method).len()
    }
}
