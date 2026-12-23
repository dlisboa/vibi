//! The LSP client against a fake server (`testing::fake_lsp`): the
//! handshake, document sync, diagnostics and crashes.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use vibi::config::Config;
use vibi::lsp::client::Spawner;
use vibi::lsp::json::Json;
use vibi::lsp::registry::health;
use vibi::obj;
use vibi::testing::fake_lsp::FakeLsp;
use vibi::testing::harness::Harness;

const MAIN: &str = "fn main() {\n    let x = 1;\n}\n";

/// A new Cargo project with `.git` and `src/main.rs` under the temp
/// directory. It has its own `.git`, so its project root is not the
/// repository of vibi.
fn project(name: &str) -> PathBuf {
    let base = fs::canonicalize(std::env::temp_dir()).expect("the temp directory");
    let dir = base.join(format!("vibi-lsp-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).expect("create the project");
    fs::create_dir_all(dir.join(".git")).expect("create .git");
    fs::write(dir.join("Cargo.toml"), "[package]\n").expect("write Cargo.toml");
    fs::write(dir.join("src/main.rs"), MAIN).expect("write main.rs");
    dir
}

/// A harness with `src/main.rs` of a new project open and the server
/// initialized.
fn start(name: &str, fake: &FakeLsp) -> (Harness, PathBuf) {
    let dir = project(name);
    let mut h = Harness::with_lsp(fake.spawner());
    h.keys(&format!(":e {}<CR>", dir.join("src/main.rs").display()));
    h.wait_until(|_| fake.methods().iter().any(|m| m == "textDocument/didOpen"));
    (h, dir)
}

fn uri_of(dir: &std::path::Path) -> String {
    format!("file://{}", dir.join("src/main.rs").display())
}

#[test]
fn fake_server_handshake() {
    let fake = FakeLsp::new();
    let (_h, dir) = start("lsp_handshake", &fake);
    assert_eq!(
        fake.methods()[..3],
        ["initialize", "initialized", "textDocument/didOpen"]
    );
    let init = &fake.received()[0];
    let encodings = init.path(&["params", "capabilities", "general", "positionEncodings"]);
    assert_eq!(
        encodings.map(Json::to_string).as_deref(),
        Some(r#"["utf-32","utf-16"]"#)
    );
    let root = init.path(&["params", "rootUri"]).and_then(Json::as_str);
    assert_eq!(root, Some(format!("file://{}", dir.display()).as_str()));
    let open = &fake.received()[2];
    let doc = open
        .path(&["params", "textDocument"])
        .expect("textDocument");
    assert_eq!(doc.get("languageId").and_then(Json::as_str), Some("rust"));
    assert_eq!(doc.get("text").and_then(Json::as_str), Some(MAIN));
}

#[test]
fn did_change_versions_increase() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lsp_versions", &fake);
    h.keys("ihi<Esc>");
    h.wait_until(|_| fake.count("textDocument/didChange") >= 2);
    h.keys("u");
    h.wait_until(|_| fake.count("textDocument/didChange") >= 3);
    let changes = fake.messages("textDocument/didChange");
    let versions: Vec<i64> = changes
        .iter()
        .filter_map(|m| m.path(&["params", "textDocument", "version"])?.as_i64())
        .collect();
    assert!(versions.windows(2).all(|w| w[0] < w[1]), "{versions:?}");
    let first = changes[0]
        .path(&["params", "contentChanges"])
        .expect("changes");
    assert_eq!(
        first.to_string(),
        r#"[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":0}},"text":"h"}]"#
    );
    let undo = changes[2]
        .path(&["params", "contentChanges"])
        .expect("changes");
    assert_eq!(
        undo.to_string(),
        format!("[{{\"text\":{}}}]", Json::from(MAIN))
    );
}

#[test]
fn did_save_on_write() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lsp_save", &fake);
    h.keys("x:w<CR>");
    h.wait_until(|_| fake.count("textDocument/didSave") == 1);
}

/// A `publishDiagnostics` for `uri` with one error at line 1, chars 8..9.
fn diagnostic(uri: &str) -> Json {
    let pos = |line: i64, character: i64| obj! { "line" => line, "character" => character };
    obj! {
        "jsonrpc" => "2.0",
        "method" => "textDocument/publishDiagnostics",
        "params" => obj! {
            "uri" => uri,
            "diagnostics" => vec![obj! {
                "range" => obj! { "start" => pos(1, 8), "end" => pos(1, 9) },
                "severity" => 1,
                "message" => "unused variable: `x`",
                "source" => "rustc",
            }],
        },
    }
}

#[test]
fn diagnostics_arrive_and_render_gutter() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("lsp_diagnostics", &fake);
    fake.send(&diagnostic(&uri_of(&dir)));
    h.wait_until(|h| !h.app.editor.current().1.diagnostics.is_empty());
    h.keys("");
    let screen = h.screen();
    let line = screen
        .lines()
        .find(|l| l.contains("let x"))
        .expect("line 2");
    assert!(line.starts_with('●'), "{line:?}");
    h.keys("]d");
    assert_eq!(h.app.editor.current().0.cursors.primary().pos, 20);
    assert!(h.screen().contains("unused variable"));
    h.keys("gg[d");
    assert_eq!(h.app.editor.current().0.cursors.primary().pos, 20);
}

#[test]
fn diagnostics_mapped_through_edit() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("lsp_diag_map", &fake);
    fake.send(&diagnostic(&uri_of(&dir)));
    h.wait_until(|h| !h.app.editor.current().1.diagnostics.is_empty());
    h.keys("Onew<Esc>");
    let diag = &h.app.editor.current().1.diagnostics[0];
    assert_eq!(diag.range, (24, 25));
}

#[test]
fn server_crash_shows_message_not_panic() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lsp_crash", &fake);
    fake.crash();
    h.wait_until(|h| h.message().is_some_and(|m| m.contains("exited")));
    h.keys("x");
    assert!(h.text().starts_with("n main"));
}

#[test]
fn no_server_for_plain_text() {
    let fake = FakeLsp::new();
    let dir = project("lsp_plain");
    fs::write(dir.join("notes.txt"), "hi\n").expect("write");
    let mut h = Harness::with_lsp(fake.spawner());
    h.keys(&format!(":e {}<CR>x", dir.join("notes.txt").display()));
    assert_eq!(fake.methods().len(), 0);
}

#[test]
fn health_lists_servers() {
    let config = Config::default();
    let cwd = std::env::current_dir().expect("cwd");
    let report = health(&config.lsp, &cwd, &cwd);
    assert!(report.contains("rust-analyzer"), "{report}");
    assert!(report.contains("rust"));
    assert!(report.contains("root:"));
    assert!(report.contains("\n  ruby-lsp\n"), "{report}");
    assert!(report.contains("\n  solargraph stdio\n"), "{report}");
    assert!(report.contains("languages: ruby"), "{report}");
}

/// A spawner that records the program and root of each start, then
/// starts `fake`.
fn recording(fake: &FakeLsp, seen: &Arc<Mutex<Vec<(String, PathBuf)>>>) -> Spawner {
    let inner = fake.spawner();
    let seen = Arc::clone(seen);
    Arc::new(move |spec, root: &Path| {
        let entry = (spec.program().to_string(), root.to_path_buf());
        seen.lock().expect("lock").push(entry);
        inner(spec, root)
    })
}

#[test]
fn ruby_file_starts_ruby_lsp() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-tmp/lsp_ruby");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("lib")).expect("create the project");
    fs::write(dir.join("Gemfile"), "source \"https://rubygems.org\"\n").expect("write");
    fs::write(dir.join("lib/app.rb"), "puts 1\n").expect("write app.rb");
    let fake = FakeLsp::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut h = Harness::with_lsp(recording(&fake, &seen));
    h.keys(&format!(":e {}<CR>", dir.join("lib/app.rb").display()));
    h.wait_until(|_| fake.count("textDocument/didOpen") == 1);
    assert_eq!(
        *seen.lock().expect("lock"),
        [("ruby-lsp".into(), dir.clone())]
    );
    let init = &fake.received()[0];
    let root = init.path(&["params", "rootUri"]).and_then(Json::as_str);
    assert_eq!(root, Some(format!("file://{}", dir.display()).as_str()));
    let open = &fake.messages("textDocument/didOpen")[0];
    let id = open.path(&["params", "textDocument", "languageId"]);
    assert_eq!(id.and_then(Json::as_str), Some("ruby"));
    h.keys(&format!(":e {}<CR>", dir.join("Gemfile").display()));
    // The event that attaches a document does not open it. The next
    // event sends `didOpen`.
    h.keys("<Esc>");
    h.wait_until(|_| fake.count("textDocument/didOpen") == 2);
    assert_eq!(
        seen.lock().expect("lock").len(),
        1,
        "one server for the root"
    );
}

#[test]
fn lsp_stop_and_restart() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lsp_restart", &fake);
    h.keys(":lsp-stop<CR>");
    h.wait_until(|_| fake.methods().iter().any(|m| m == "exit"));
    assert!(h.app.editor.current().1.lsp.is_none());
    h.keys("x");
    assert_eq!(fake.count("textDocument/didChange"), 0);
    h.keys(":lsp-restart<CR>");
    assert!(
        h.message()
            .is_some_and(|m| m.contains("No language server is running")),
        "{:?}",
        h.message()
    );
    assert_eq!(fake.count("initialize"), 1, "restart starts nothing");
    h.keys(":lsp-start<CR>");
    h.wait_until(|_| fake.count("initialize") == 2);
    assert!(h.app.editor.current().1.lsp.is_some());
    h.keys(":lsp-start<CR>");
    assert!(h.message().is_some_and(|m| m.contains("running already")));
    let fake2 = FakeLsp::new();
    let (mut h, _) = start("lsp_restart2", &fake2);
    h.keys(":lsp-restart<CR>");
    h.wait_until(|_| fake2.count("initialize") == 2 && fake2.count("textDocument/didOpen") == 2);
}

/// A new project with `src/{file}` that holds `text`, open in a harness
/// with an LSP client. Return the harness and the URI of the file.
fn open_file(name: &str, file: &str, text: &str, fake: &FakeLsp) -> (Harness, String) {
    let dir = project(name);
    let path = dir.join("src").join(file);
    fs::write(&path, text).expect("write the file");
    let mut h = Harness::with_lsp(fake.spawner());
    h.keys(&format!(":e {}<CR>", path.display()));
    (h, format!("file://{}", path.display()))
}

/// The `uri` and `languageId` of the `textDocument` of `msg`.
fn doc_of(msg: &Json) -> (Option<&str>, Option<&str>) {
    let field = |name| msg.path(&["params", "textDocument", name])?.as_str();
    (field("uri"), field("languageId"))
}

#[test]
fn filetype_change_reopens_document() {
    let fake = FakeLsp::new();
    let text = "let a = 1;\nlet x = 1;\n";
    let (mut h, uri) = open_file("lsp_ft_reopen", "a.js", text, &fake);
    h.wait_until(|_| fake.count("textDocument/didOpen") == 1);
    fake.send(&diagnostic(&uri));
    h.wait_until(|h| !h.app.editor.current().1.diagnostics.is_empty());
    h.keys(":filetype typescript<CR>");
    let old = &h.app.editor.current().1.diagnostics;
    assert_eq!(old.len(), 0, "a change of language clears the diagnostics");
    // The event that attaches the document does not open it.
    h.keys("<Esc>");
    h.wait_until(|_| fake.count("textDocument/didOpen") == 2);
    let methods = fake.methods();
    let docs: Vec<&str> = methods
        .iter()
        .map(String::as_str)
        .filter(|m| m.starts_with("textDocument/"))
        .collect();
    assert_eq!(
        docs,
        [
            "textDocument/didOpen",
            "textDocument/didClose",
            "textDocument/didOpen"
        ]
    );
    let close = &fake.messages("textDocument/didClose")[0];
    assert_eq!(doc_of(close).0, Some(uri.as_str()));
    let open = &fake.messages("textDocument/didOpen")[1];
    assert_eq!(doc_of(open), (Some(uri.as_str()), Some("typescript")));
    assert_eq!(fake.count("initialize"), 1, "one server for both languages");
}

#[test]
fn filetype_change_to_language_without_server_closes_document() {
    let fake = FakeLsp::new();
    let (mut h, uri) = open_file("lsp_ft_close", "a.json", "{}\n", &fake);
    h.wait_until(|_| fake.count("textDocument/didOpen") == 1);
    h.keys(":filetype yaml<CR><Esc>");
    h.wait_until(|_| fake.count("textDocument/didClose") == 1);
    let close = &fake.messages("textDocument/didClose")[0];
    assert_eq!(doc_of(close).0, Some(uri.as_str()));
    assert!(h.app.editor.current().1.lsp.is_none());
    h.keys("x");
    assert_eq!(fake.count("textDocument/didOpen"), 1);
    assert_eq!(fake.count("textDocument/didChange"), 0);
    assert_eq!(fake.count("exit"), 0, "the server stays for other buffers");
}

#[test]
fn filetype_change_on_buffer_without_server() {
    let fake = FakeLsp::new();
    let (mut h, uri) = open_file("lsp_ft_none", "notes.txt", "{}\n", &fake);
    h.keys(":filetype yaml<CR><Esc>x");
    assert_eq!(fake.methods().len(), 0);
    assert!(h.app.editor.current().1.lsp.is_none());
    h.keys("u:filetype json<CR><Esc>");
    h.wait_until(|_| fake.count("textDocument/didOpen") == 1);
    let open = &fake.messages("textDocument/didOpen")[0];
    assert_eq!(doc_of(open), (Some(uri.as_str()), Some("json")));
}

#[test]
fn reload_that_removes_the_override_closes_document() {
    let fake = FakeLsp::new();
    let (mut h, uri) = open_file("lsp_ft_reload", "notes.txt", "{}\n", &fake);
    h.keys(":filetype json<CR><Esc>");
    h.wait_until(|_| fake.count("textDocument/didOpen") == 1);
    h.keys(":e<CR><Esc>");
    h.wait_until(|_| fake.count("textDocument/didClose") == 1);
    let close = &fake.messages("textDocument/didClose")[0];
    assert_eq!(doc_of(close).0, Some(uri.as_str()));
    let doc = h.app.editor.current().1;
    assert_eq!(doc.language(), None);
    assert!(doc.lsp.is_none());
    h.keys("x");
    assert_eq!(fake.count("textDocument/didChange"), 0);
}

#[test]
fn reload_reopens_document_with_detected_language() {
    let fake = FakeLsp::new();
    let (mut h, _) = open_file("lsp_ft_reload_js", "a.js", "let a;\n", &fake);
    h.wait_until(|_| fake.count("textDocument/didOpen") == 1);
    h.keys(":filetype typescript<CR><Esc>");
    h.wait_until(|_| fake.count("textDocument/didOpen") == 2);
    h.keys(":e<CR><Esc>");
    h.wait_until(|_| fake.count("textDocument/didOpen") == 3);
    let open = &fake.messages("textDocument/didOpen")[2];
    assert_eq!(doc_of(open).1, Some("javascript"));
    assert_eq!(fake.count("textDocument/didClose"), 2);
}

#[test]
fn first_save_attaches_the_server_of_the_new_language() {
    let fake = FakeLsp::new();
    let dir = project("lsp_first_save");
    let path = dir.join("src/x.json");
    let mut h = Harness::with_lsp(fake.spawner());
    h.keys("i{}<Esc>");
    h.keys(&format!(":w {}<CR><Esc>", path.display()));
    h.wait_until(|_| fake.count("textDocument/didOpen") == 1);
    let open = &fake.messages("textDocument/didOpen")[0];
    let uri = format!("file://{}", path.display());
    assert_eq!(doc_of(open), (Some(uri.as_str()), Some("json")));
}

/// A spawner that connects the JSON server to `json` and every other
/// server to `other`, so that each fake is one server.
fn two_servers(json: &FakeLsp, other: &FakeLsp) -> Spawner {
    let (json, other) = (json.spawner(), other.spawner());
    Arc::new(move |spec, root: &Path| {
        if spec.program() == "vscode-json-language-server" {
            json(spec, root)
        } else {
            other(spec, root)
        }
    })
}

#[test]
fn old_server_diagnostics_do_not_replace_new_ones() {
    let (json, toml) = (FakeLsp::new(), FakeLsp::new());
    let dir = project("lsp_ft_diag");
    let path = dir.join("src/a.json");
    fs::write(&path, "{}\n\"aaaaaaaaaa\"\n").expect("write a.json");
    let uri = format!("file://{}", path.display());
    let mut h = Harness::with_lsp(two_servers(&json, &toml));
    h.keys(&format!(":e {}<CR>", path.display()));
    h.wait_until(|_| json.count("textDocument/didOpen") == 1);
    h.keys(":filetype toml<CR><Esc>");
    h.wait_until(|_| toml.count("textDocument/didOpen") == 1);
    toml.send(&diagnostic(&uri));
    h.wait_until(|h| !h.app.editor.current().1.diagnostics.is_empty());
    let empty: Vec<Json> = Vec::new();
    json.send(&obj! {
        "jsonrpc" => "2.0",
        "method" => "textDocument/publishDiagnostics",
        "params" => obj! { "uri" => uri.as_str(), "diagnostics" => empty },
    });
    // The server handles its messages in order: after this message, the
    // client has handled the diagnostics too.
    json.send(&obj! {
        "jsonrpc" => "2.0",
        "method" => "window/showMessage",
        "params" => obj! { "type" => 3, "message" => "json done" },
    });
    h.wait_until(|h| h.message().as_deref() == Some("json done"));
    assert_eq!(h.app.editor.current().1.diagnostics.len(), 1);
}
