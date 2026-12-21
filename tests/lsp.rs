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
    assert!(h.app.editor.current().1.lsp.is_empty());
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
    assert!(!h.app.editor.current().1.lsp.is_empty());
    h.keys(":lsp-start<CR>");
    assert!(h.message().is_some_and(|m| m.contains("running already")));
    let fake2 = FakeLsp::new();
    let (mut h, _) = start("lsp_restart2", &fake2);
    h.keys(":lsp-restart<CR>");
    h.wait_until(|_| fake2.count("initialize") == 2 && fake2.count("textDocument/didOpen") == 2);
}
