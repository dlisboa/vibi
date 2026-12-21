//! The LSP features against real servers: rust-analyzer and ruby-lsp.
//! Ignored by default: run with `cargo test --test lsp_real -- --ignored`
//! when the servers are on `PATH` (`rustup component add rust-analyzer`,
//! `gem install ruby-lsp`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use vibi::lsp::client::process_spawner;
use vibi::testing::harness::Harness;

/// A copy of `files` of `tests/fixtures/<fixture>` under the temp
/// directory, with its own `.git`. The servers write files in the
/// project, so they never run in `tests/fixtures`. Inside the repository
/// the project root, and thus the server root, would be vibi itself.
fn demo(fixture: &str, files: &[&str], name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let base = fs::canonicalize(std::env::temp_dir()).expect("the temp directory");
    let dir = base.join(format!("vibi-lsp-real-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(".git")).expect("create .git");
    for file in files {
        let to = dir.join(file);
        fs::create_dir_all(to.parent().expect("a parent")).expect("create");
        fs::copy(root.join("tests/fixtures").join(fixture).join(file), to).expect("copy");
    }
    dir
}

/// A harness with `file` of `dir` open and its server initialized.
fn open_file(dir: &Path, file: &str) -> Harness {
    let mut h = Harness::with_lsp(process_spawner());
    h.keys(&format!(":e {}<CR>", dir.join(file).display()));
    h.wait_until(|h| h.app.editor.current().1.lsp.iter().any(|l| l.version > 0));
    h
}

fn open(name: &str) -> Harness {
    let dir = demo("lsp-demo", &["Cargo.toml", "src/main.rs"], name);
    open_file(&dir, "src/main.rs")
}

/// Repeat `keys` until `done`, for a server that is still indexing.
fn retry(h: &mut Harness, keys: &str, done: impl Fn(&Harness) -> bool) {
    for _ in 0..30 {
        h.keys(keys);
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        while std::time::Instant::now() < deadline && !done(h) {
            h.wait_until(|_| true);
            std::thread::sleep(Duration::from_millis(50));
            h.pump();
        }
        if done(h) {
            return;
        }
    }
    panic!("no result for {keys:?}: {:?}", h.message());
}

#[test]
#[ignore = "needs rust-analyzer"]
fn real_goto_rename_complete() {
    let mut h = open("lsp_real");
    h.keys("7Gfd");
    retry(&mut h, "gd", |h| {
        h.app.editor.current().0.cursors.primary().pos == 24
    });
    h.keys("<C-o>");
    retry(&mut h, "<Space>r<C-u>sum<CR>", |h| {
        h.text().contains("fn sum") && h.text().contains("= sum(")
    });
    h.keys("9GOlet z = su");
    retry(&mut h, "", |h| h.app.layers.has("menu"));
    h.keys("<CR><Esc>");
    assert!(h.text().contains("let z = sum"), "{}", h.text());
}

#[test]
#[ignore = "needs ruby-lsp"]
fn real_ruby_lsp_goto() {
    let dir = demo(
        "ruby-demo",
        &["Gemfile", "Gemfile.lock", "lib/demo.rb"],
        "lsp_real_ruby",
    );
    let mut h = open_file(&dir, "lib/demo.rb");
    let server = h
        .app
        .lsp
        .as_ref()
        .and_then(|l| l.registry.servers().first());
    assert_eq!(
        server.map(|s| (s.language, s.root.clone())),
        Some(("ruby", dir))
    );
    h.keys("9Gfd");
    retry(&mut h, "gd", |h| {
        let (view, doc) = h.app.editor.current();
        doc.text.char_to_line(view.cursors.primary().pos) == 3
    });
}
