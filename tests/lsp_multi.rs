//! Multiple language servers per buffer: concurrent attach, fallback
//! groups, per-server sync and encodings, diagnostics merging and crash
//! isolation, capability routing, multi-result merging, and `:lsp-*`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use vibi::config::lsp::{LspConfig, ServerSpec};
use vibi::lsp::client::Spawner;
use vibi::lsp::json::Json;
use vibi::lsp::registry::health;
use vibi::obj;
use vibi::testing::fake_lsp::FakeLsp;
use vibi::testing::harness::Harness;

const MAIN: &str = "fn main() {\n    let x = 1;\n}\n";

fn project(name: &str, text: &str) -> PathBuf {
    let base = fs::canonicalize(std::env::temp_dir()).expect("temp dir");
    let dir = base.join(format!("vibi-lsp-multi-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).expect("create src");
    fs::create_dir_all(dir.join(".git")).expect("create .git");
    fs::write(dir.join("Cargo.toml"), "[package]\n").expect("write Cargo.toml");
    fs::write(dir.join("src/main.rs"), text).expect("write main.rs");
    dir
}

fn rust_spec(cmd: &str) -> ServerSpec {
    ServerSpec {
        languages: vec!["rust"],
        command: vec![cmd.into()],
        roots: vec!["Cargo.toml", ".git"],
        init_options: None,
        fallback_group: None,
    }
}

fn two_rust_config() -> LspConfig {
    LspConfig {
        servers: vec![rust_spec("server-a"), rust_spec("server-b")],
    }
}

fn route_spawner(entries: Vec<(&'static str, FakeLsp)>) -> Spawner {
    Arc::new(move |spec, _root| {
        for (name, fake) in &entries {
            if spec.program() == *name {
                return fake.connect();
            }
        }
        Err(io::Error::new(io::ErrorKind::NotFound, "not found"))
    })
}

fn start_two(name: &str, text: &str, a: &FakeLsp, b: &FakeLsp) -> (Harness, PathBuf) {
    let dir = project(name, text);
    let spawner = route_spawner(vec![("server-a", a.clone()), ("server-b", b.clone())]);
    let mut h = Harness::with_lsp_config(two_rust_config(), spawner);
    h.keys(&format!(":e {}<CR>", dir.join("src/main.rs").display()));
    h.wait_until(|_| a.count("textDocument/didOpen") == 1 && b.count("textDocument/didOpen") == 1);
    (h, dir)
}

fn uri(dir: &Path, file: &str) -> String {
    format!("file://{}", dir.join("src").join(file).display())
}

fn pos(line: i64, character: i64) -> Json {
    obj! { "line" => line, "character" => character }
}

fn range(l1: i64, c1: i64, l2: i64, c2: i64) -> Json {
    obj! { "start" => pos(l1, c1), "end" => pos(l2, c2) }
}

fn publish_diags(fake: &FakeLsp, file_uri: &str, diags: Vec<Json>) {
    fake.send(&obj! {
        "jsonrpc" => "2.0",
        "method" => "textDocument/publishDiagnostics",
        "params" => obj! {
            "uri" => file_uri,
            "diagnostics" => diags,
        },
    });
}

fn diag_json(line: i64, c1: i64, c2: i64, severity: i64, msg: &str, source: &str) -> Json {
    obj! {
        "range" => range(line, c1, line, c2),
        "severity" => severity,
        "message" => msg,
        "source" => source,
    }
}

#[test]
fn two_servers_receive_full_lifecycle() {
    let a = FakeLsp::new();
    let b = FakeLsp::new();
    let (mut h, _dir) = start_two("lifecycle", MAIN, &a, &b);
    h.keys("ihi<Esc>");
    h.wait_until(|_| {
        a.count("textDocument/didChange") >= 2 && b.count("textDocument/didChange") >= 2
    });
    h.keys(":w<CR>");
    h.wait_until(|_| a.count("textDocument/didSave") == 1 && b.count("textDocument/didSave") == 1);
    h.keys(":bd<CR>");
    h.wait_until(|_| {
        a.count("textDocument/didClose") == 1 && b.count("textDocument/didClose") == 1
    });
}

#[test]
fn two_servers_use_their_own_position_encodings() {
    let a = FakeLsp::new();
    let b = FakeLsp::new();
    a.on("initialize", |_| {
        obj! {
            "capabilities" => obj! {
                "positionEncoding" => "utf-32",
                "textDocumentSync" => 2,
                "completionProvider" => obj! {},
            },
        }
    });
    b.on("initialize", |_| {
        obj! {
            "capabilities" => obj! {
                "positionEncoding" => "utf-16",
                "textDocumentSync" => 2,
                "completionProvider" => obj! {},
            },
        }
    });
    // Line 0: `// 😀 ab`
    // UTF-32 indices: `/`0 `/`1 ` `2 `😀`3 ` `4 `a`5 `b`6
    // UTF-16 indices: `/`0 `/`1 ` `2 `😀`3..5 ` `5 `a`6 `b`7
    let text = "// 😀 ab\n";
    let (mut h, dir) = start_two("encodings", text, &a, &b);
    let main_uri = uri(&dir, "main.rs");

    // Insert `z` at the end of line 0 (char index 7; UTF-32 col 7, UTF-16 col 8).
    h.keys("Az<Esc>");
    h.wait_until(|_| {
        a.count("textDocument/didChange") == 1 && b.count("textDocument/didChange") == 1
    });
    let a_col = a.messages("textDocument/didChange")[0]
        .path(&["params", "contentChanges"])
        .and_then(Json::as_arr)
        .and_then(|arr| arr.first())
        .and_then(|c| c.path(&["range", "start", "character"]))
        .and_then(Json::as_i64);
    let b_col = b.messages("textDocument/didChange")[0]
        .path(&["params", "contentChanges"])
        .and_then(Json::as_arr)
        .and_then(|arr| arr.first())
        .and_then(|c| c.path(&["range", "start", "character"]))
        .and_then(Json::as_i64);
    assert_eq!(a_col, Some(7), "server A uses utf-32");
    assert_eq!(b_col, Some(8), "server B uses utf-16");

    // Diagnostics on `abz`: UTF-32 5..8, UTF-16 6..9 -> both map to char range (5, 8).
    publish_diags(&a, &main_uri, vec![diag_json(0, 5, 8, 1, "from a", "a")]);
    publish_diags(&b, &main_uri, vec![diag_json(0, 6, 9, 2, "from b", "b")]);
    h.wait_until(|h| h.app.editor.current().1.diagnostics.len() == 2);
    let diags = &h.app.editor.current().1.diagnostics;
    assert_eq!(diags[0].range, (5, 8));
    assert_eq!(diags[1].range, (5, 8));

    // Completion from server B replaces `abz` using UTF-16 range 6..9.
    a.on("textDocument/completion", |_| Json::Arr(Vec::new()));
    b.on("textDocument/completion", |_| {
        Json::Arr(vec![obj! {
            "label" => "abz_done",
            "textEdit" => obj! { "range" => range(0, 6, 0, 9), "newText" => "abz_done" },
        }])
    });
    h.keys("A<C-x><C-o>");
    h.wait_until(|h| h.app.layers.has("menu"));
    h.keys("<CR><Esc>");
    assert_eq!(h.text(), "// 😀 abz_done\n");
}

#[test]
fn diagnostics_merge_and_clear_independently() {
    let a = FakeLsp::new();
    let b = FakeLsp::new();
    let (mut h, dir) = start_two("diags", MAIN, &a, &b);
    let main_uri = uri(&dir, "main.rs");

    publish_diags(&a, &main_uri, vec![diag_json(0, 3, 7, 1, "err a", "a")]);
    publish_diags(&b, &main_uri, vec![diag_json(1, 8, 9, 2, "warn b", "b")]);
    h.wait_until(|h| h.app.editor.current().1.diagnostics.len() == 2);

    // Server A publishing empty diagnostics must not wipe Server B's diagnostics.
    publish_diags(&a, &main_uri, vec![]);
    h.wait_until(|h| h.app.editor.current().1.diagnostics.len() == 1);
    assert_eq!(h.app.editor.current().1.diagnostics[0].message, "warn b");

    // Re-publish A, edit above both, then verify both map through the edit.
    publish_diags(&a, &main_uri, vec![diag_json(0, 3, 7, 1, "err a", "a")]);
    h.wait_until(|h| h.app.editor.current().1.diagnostics.len() == 2);
    h.keys("Otop<Esc>");
    let diags = &h.app.editor.current().1.diagnostics;
    assert_eq!(diags[0].range, (7, 11), "A mapped down by 4 chars");
    assert_eq!(diags[1].range, (24, 25), "B mapped down by 4 chars");

    // Crash Server A: only A's diagnostics disappear; B stays alive and keeps syncing.
    let b_changes_before = b.count("textDocument/didChange");
    a.crash();
    h.wait_until(|h| h.app.editor.current().1.diagnostics.len() == 1);
    assert_eq!(h.app.editor.current().1.diagnostics[0].message, "warn b");
    assert!(h.app.editor.has_lsp(), "server B is still attached");
    h.keys("x");
    h.wait_until(|_| b.count("textDocument/didChange") > b_changes_before);
}

#[test]
fn ruby_fallback_preserves_single_primary_and_allows_concurrent_linter() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-tmp/lsp_multi_ruby");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("lib")).expect("create lib");
    fs::write(dir.join("Gemfile"), "source \"https://rubygems.org\"\n").expect("write Gemfile");
    fs::write(dir.join("lib/app.rb"), "puts 1\n").expect("write app.rb");

    let mut cfg = LspConfig::defaults();
    cfg.servers.push(ServerSpec {
        languages: vec!["ruby"],
        command: vec!["rubocop".into(), "--lsp".into()],
        roots: vec!["Gemfile", ".git"],
        init_options: None,
        fallback_group: None,
    });

    // Case 1: ruby-lsp, solargraph and rubocop all exist -> only ruby-lsp + rubocop start.
    let ruby_lsp = FakeLsp::new();
    let solargraph = FakeLsp::new();
    let rubocop = FakeLsp::new();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let spawner: Spawner = {
        let (r, s, c, seen) = (
            ruby_lsp.clone(),
            solargraph.clone(),
            rubocop.clone(),
            Arc::clone(&seen),
        );
        Arc::new(move |spec, _root| {
            seen.lock().expect("lock").push(spec.program().to_string());
            match spec.program() {
                "ruby-lsp" => r.connect(),
                "solargraph" => s.connect(),
                "rubocop" => c.connect(),
                _ => Err(io::Error::new(io::ErrorKind::NotFound, "not found")),
            }
        })
    };
    let mut h = Harness::with_lsp_config(cfg.clone(), spawner);
    h.keys(&format!(":e {}<CR>", dir.join("lib/app.rb").display()));
    h.wait_until(|_| {
        ruby_lsp.count("textDocument/didOpen") == 1 && rubocop.count("textDocument/didOpen") == 1
    });
    assert_eq!(*seen.lock().expect("lock"), ["ruby-lsp", "rubocop"]);
    assert_eq!(solargraph.count("initialize"), 0);

    // Case 2: ruby-lsp missing -> solargraph + rubocop start.
    let solargraph2 = FakeLsp::new();
    let rubocop2 = FakeLsp::new();
    let spawner2 = route_spawner(vec![
        ("solargraph", solargraph2.clone()),
        ("rubocop", rubocop2.clone()),
    ]);
    let mut h2 = Harness::with_lsp_config(cfg, spawner2);
    h2.keys(&format!(":e {}<CR>", dir.join("lib/app.rb").display()));
    h2.wait_until(|_| {
        solargraph2.count("textDocument/didOpen") == 1
            && rubocop2.count("textDocument/didOpen") == 1
    });
}

#[test]
fn capability_based_routing_for_single_response_requests() {
    let fmt = FakeLsp::new();
    let ide = FakeLsp::new();
    fmt.on("initialize", |_| {
        obj! {
            "capabilities" => obj! {
                "positionEncoding" => "utf-32",
                "textDocumentSync" => 2,
                "documentFormattingProvider" => true,
            },
        }
    });
    ide.on("initialize", |_| {
        obj! {
            "capabilities" => obj! {
                "positionEncoding" => "utf-32",
                "textDocumentSync" => 2,
                "definitionProvider" => true,
                "hoverProvider" => true,
                "renameProvider" => true,
                "signatureHelpProvider" => obj! {},
                "documentRangeFormattingProvider" => true,
            },
        }
    });
    let (mut h, dir) = start_two("caps", MAIN, &fmt, &ide);
    let main_uri = uri(&dir, "main.rs");

    fmt.on("textDocument/formatting", |_| {
        Json::Arr(vec![
            obj! { "range" => range(1, 0, 1, 4), "newText" => "  " },
        ])
    });
    ide.on("textDocument/definition", {
        let main_uri = main_uri.clone();
        move |_| obj! { "uri" => main_uri.as_str(), "range" => range(0, 3, 0, 7) }
    });
    ide.on("textDocument/hover", |_| {
        obj! { "contents" => "hover from ide" }
    });
    ide.on("textDocument/rename", {
        let main_uri = main_uri.clone();
        move |p| {
            let name = p.get("newName").and_then(Json::as_str).unwrap_or("");
            let mut changes = obj! {};
            changes.set(
                &main_uri,
                vec![obj! { "range" => range(1, 8, 1, 9), "newText" => name }],
            );
            obj! { "changes" => changes }
        }
    });
    ide.on("textDocument/signatureHelp", |_| {
        obj! { "signatures" => vec![obj! { "label" => "fn main()" }], "activeSignature" => 0 }
    });
    ide.on("textDocument/rangeFormatting", |_| {
        Json::Arr(vec![
            obj! { "range" => range(1, 0, 1, 2), "newText" => "    " },
        ])
    });

    // Hover goes to `ide`, not `fmt`.
    h.keys("K");
    h.wait_until(|h| h.app.layers.has("hover"));
    assert!(h.screen().contains("hover from ide"));
    assert_eq!(fmt.count("textDocument/hover"), 0);
    h.keys("<Esc>");

    // Definition goes to `ide`, not `fmt`.
    h.keys("jwgd");
    h.wait_until(|h| h.app.editor.current().0.cursors.primary().pos == 3);
    assert_eq!(fmt.count("textDocument/definition"), 0);

    // Signature help goes to `ide`.
    h.keys("A<C-k>");
    h.wait_until(|h| h.message().is_some_and(|m| m.contains("fn main()")));
    assert_eq!(fmt.count("textDocument/signatureHelp"), 0);
    h.keys("<Esc>");

    // Rename goes to `ide`.
    h.keys("ggj<Space>r<C-u>y<CR>");
    h.wait_until(|h| h.text().contains("let y = 1;"));
    assert_eq!(fmt.count("textDocument/rename"), 0);

    // Formatting goes to `fmt` (only `fmt` advertises documentFormattingProvider).
    h.keys(":format<CR>");
    h.wait_until(|h| h.text().contains("\n  let y"));
    assert_eq!(ide.count("textDocument/formatting"), 0);

    // Range formatting (`==`) goes to `ide` (only `ide` advertises documentRangeFormattingProvider).
    h.keys("ggj==");
    h.wait_until(|h| h.text().contains("\n    let y"));
    assert_eq!(fmt.count("textDocument/rangeFormatting"), 0);
}

#[test]
fn code_actions_merge_and_execute_on_originating_server() {
    let a = FakeLsp::new();
    let b = FakeLsp::new();
    let (mut h, dir) = start_two("actions", MAIN, &a, &b);
    let main_uri = uri(&dir, "main.rs");

    a.on("textDocument/codeAction", |_| {
        Json::Arr(vec![
            obj! { "title" => "Action from A", "command" => "a.cmd" },
        ])
    });
    b.on("textDocument/codeAction", move |_| {
        let mut changes = obj! {};
        changes.set(
            &main_uri,
            vec![obj! { "range" => range(1, 8, 1, 9), "newText" => "_x" }],
        );
        Json::Arr(vec![
            obj! { "title" => "Fix from B", "edit" => obj! { "changes" => changes } },
            obj! { "title" => "Run on B", "command" => "b.cmd" },
        ])
    });

    h.keys("jw<Space>a");
    h.wait_until(|h| h.app.layers.has("menu"));
    let screen = h.screen();
    assert!(screen.contains("1. Action from A"), "{screen}");
    assert!(screen.contains("2. Fix from B"), "{screen}");
    assert!(screen.contains("3. Run on B"), "{screen}");

    // Pick action 2 (from B): applies B's edit.
    h.keys("2");
    assert_eq!(h.text(), "fn main() {\n    let _x = 1;\n}\n");

    // Pick action 3 (from B): sends executeCommand to B only.
    h.keys("<Space>a");
    h.wait_until(|h| h.app.layers.has("menu"));
    h.keys("3");
    h.wait_until(|_| b.count("workspace/executeCommand") == 1);
    assert_eq!(a.count("workspace/executeCommand"), 0);
}

#[test]
fn completions_merge_and_triggers_work_across_servers() {
    let a = FakeLsp::new();
    let b = FakeLsp::new();
    a.on("initialize", |_| {
        obj! {
            "capabilities" => obj! {
                "positionEncoding" => "utf-32",
                "textDocumentSync" => 2,
                "completionProvider" => obj! { "triggerCharacters" => vec!["."] },
            },
        }
    });
    b.on("initialize", |_| {
        obj! {
            "capabilities" => obj! {
                "positionEncoding" => "utf-32",
                "textDocumentSync" => 2,
                "completionProvider" => obj! { "triggerCharacters" => vec![":"] },
            },
        }
    });
    let (mut h, _dir) = start_two("completions", MAIN, &a, &b);

    a.on("textDocument/completion", |_| {
        obj! { "isIncomplete" => false, "items" => vec![obj! { "label" => "foo_a" }] }
    });
    b.on("textDocument/completion", |_| {
        obj! { "isIncomplete" => false, "items" => vec![obj! { "label" => "foo_b" }] }
    });

    // `:` is a trigger char of server B -> triggers completion from both servers.
    h.keys("Go:");
    h.wait_until(|h| h.app.layers.has("menu"));
    let screen = h.screen();
    assert!(screen.contains("foo_a"), "{screen}");
    assert!(screen.contains("foo_b"), "{screen}");
    // Select second item (`foo_b`).
    h.keys("<C-n><CR><Esc>");
    assert_eq!(h.text(), format!("{MAIN}:foo_b\n"));
}

#[test]
fn references_and_document_symbols_merge_across_servers() {
    let a = FakeLsp::new();
    let b = FakeLsp::new();
    let (mut h, dir) = start_two("refs_syms", MAIN, &a, &b);
    let main_uri = uri(&dir, "main.rs");

    // References: A returns (0, 3) and (1, 8); B returns (1, 8) (duplicate) and (0, 0).
    a.on("textDocument/references", {
        let u = main_uri.clone();
        move |_| {
            Json::Arr(vec![
                obj! { "uri" => u.as_str(), "range" => range(0, 3, 0, 7) },
                obj! { "uri" => u.as_str(), "range" => range(1, 8, 1, 9) },
            ])
        }
    });
    b.on("textDocument/references", {
        let u = main_uri.clone();
        move |_| {
            Json::Arr(vec![
                obj! { "uri" => u.as_str(), "range" => range(1, 8, 1, 9) },
                obj! { "uri" => u.as_str(), "range" => range(0, 0, 0, 2) },
            ])
        }
    });
    h.keys("gr");
    h.wait_until(|h| h.app.layers.has("picker"));
    assert_eq!(
        h.app.editor.quickfix.items.len(),
        3,
        "merged and deduplicated"
    );
    h.keys("<Esc>");

    // Document symbols: A returns `main`, B returns `x`.
    a.on("textDocument/documentSymbol", |_| {
        Json::Arr(vec![obj! {
            "name" => "main",
            "kind" => 12,
            "range" => range(0, 0, 2, 1),
            "selectionRange" => range(0, 3, 0, 7),
        }])
    });
    b.on("textDocument/documentSymbol", move |_| {
        Json::Arr(vec![obj! {
            "name" => "x",
            "kind" => 13,
            "location" => obj! { "uri" => main_uri.as_str(), "range" => range(1, 8, 1, 9) },
        }])
    });
    h.keys("<Space>s");
    h.wait_until(|h| h.app.layers.has("picker"));
    let screen = h.screen();
    assert!(screen.contains("1: main"), "{screen}");
    assert!(screen.contains("2: x"), "{screen}");
}

#[test]
fn lsp_ex_commands_support_optional_server_name_and_health() {
    let a = FakeLsp::new();
    let b = FakeLsp::new();
    let (mut h, dir) = start_two("ex_cmds", MAIN, &a, &b);
    let main_uri = uri(&dir, "main.rs");

    publish_diags(&a, &main_uri, vec![diag_json(0, 3, 7, 1, "err a", "a")]);
    publish_diags(&b, &main_uri, vec![diag_json(1, 8, 9, 2, "warn b", "b")]);
    h.wait_until(|h| h.app.editor.current().1.diagnostics.len() == 2);

    // Stop only server-b.
    h.keys(":lsp-stop server-b<CR>");
    h.wait_until(|_| b.count("exit") == 1);
    assert_eq!(a.count("exit"), 0, "server-a stays running");
    assert_eq!(h.app.editor.current().1.diagnostics.len(), 1);
    assert_eq!(h.app.editor.current().1.diagnostics[0].message, "err a");

    // Restart only server-a: server-b must stay stopped!
    h.keys(":lsp-restart server-a<CR>");
    h.wait_until(|_| a.count("initialize") == 2 && a.count("textDocument/didOpen") == 2);
    assert_eq!(b.count("initialize"), 1, "server-b was not restarted");

    // Start server-b explicitly.
    h.keys(":lsp-start server-b<CR>");
    h.wait_until(|_| b.count("initialize") == 2 && b.count("textDocument/didOpen") == 2);

    // Stop all attached servers.
    h.keys(":lsp-stop<CR>");
    h.wait_until(|_| a.count("exit") == 2 && b.count("exit") == 2);
    assert!(!h.app.editor.has_lsp());

    // Start all attached servers again.
    h.keys(":lsp-start<CR>");
    h.wait_until(|_| a.count("initialize") == 3 && b.count("initialize") == 3);

    // `:lsp-log` with no args opens first server log and notes the other.
    h.keys(":lsp-log<CR>");
    let default_log_msg = h.message().unwrap_or_default();
    assert!(
        default_log_msg.contains("lsp-server-a.log"),
        "{default_log_msg}"
    );
    assert!(default_log_msg.contains("server-b"), "{default_log_msg}");
    h.keys("<C-o>");

    // `:lsp-log server-b` targets `lsp-server-b.log`.
    h.keys(":lsp-log server-b<CR>");
    let msg = h.message().unwrap_or_default();
    assert!(msg.contains("lsp-server-b.log"), "{msg}");

    // `health` shows fallback group for Ruby defaults.
    let report = health(&LspConfig::defaults(), &dir, &dir);
    assert!(report.contains("fallback:  ruby"), "{report}");
    assert!(report.contains("fallback:  python"), "{report}");
}

#[test]
fn unsupported_capability_reports_clean_error_without_sending() {
    let fmt = FakeLsp::new();
    fmt.on("initialize", |_| {
        obj! {
            "capabilities" => obj! {
                "positionEncoding" => "utf-32",
                "textDocumentSync" => 2,
                "documentFormattingProvider" => true,
            },
        }
    });
    let dir = project("no_cap", MAIN);
    let cfg = LspConfig {
        servers: vec![rust_spec("fmt-only")],
    };
    let spawner = route_spawner(vec![("fmt-only", fmt.clone())]);
    let mut h = Harness::with_lsp_config(cfg, spawner);
    h.keys(&format!(":e {}<CR>", dir.join("src/main.rs").display()));
    h.wait_until(|_| fmt.count("textDocument/didOpen") == 1);

    h.keys("gd");
    assert_eq!(
        h.message().as_deref(),
        Some("No language server supports definition")
    );
    assert_eq!(fmt.count("textDocument/definition"), 0);

    h.keys("gr");
    assert_eq!(
        h.message().as_deref(),
        Some("No language server supports references")
    );
    assert_eq!(fmt.count("textDocument/references"), 0);
}
