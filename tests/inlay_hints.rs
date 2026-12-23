//! LSP inlay hints: capability gating, `:set inlayhints`, `<Space>i` temporary
//! toggle/peek, debouncing, stale-reply rejection, inline rendering, cursor
//! alignment, horizontal scrolling, soft-wrap and snapshots.

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};

use vibi::lsp::json::Json;
use vibi::obj;
use vibi::testing::fake_lsp::FakeLsp;
use vibi::testing::harness::Harness;
use vibi::ui::style::{Modifiers, Style};

const SAMPLE: &str = "fn main() {\n    let x = add(1, 2);\n}\n";

fn project(name: &str, content: &str) -> PathBuf {
    let base = fs::canonicalize(std::env::temp_dir()).expect("temp dir");
    let dir = base.join(format!("vibi-inlay-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).expect("create src");
    fs::create_dir_all(dir.join(".git")).expect("create .git");
    fs::write(dir.join("Cargo.toml"), "[package]\n").expect("write Cargo.toml");
    fs::write(dir.join("src/main.rs"), content).expect("write main.rs");
    dir
}

fn inlay_server(provider: Json) -> FakeLsp {
    let fake = FakeLsp::new();
    fake.on("initialize", move |_| {
        obj! {
            "capabilities" => obj! {
                "positionEncoding" => "utf-32",
                "textDocumentSync" => 2,
                "inlayHintProvider" => provider.clone(),
            },
        }
    });
    fake
}

fn start_with_size(
    name: &str,
    content: &str,
    fake: &FakeLsp,
    w: u16,
    h: u16,
) -> (Harness, PathBuf) {
    let dir = project(name, content);
    let mut harness = Harness::with_lsp(fake.spawner());
    harness.app.backend_mut().resize(w, h);
    harness
        .keys(&format!(":e {}<CR>", dir.join("src/main.rs").display()))
        .wait_until(|_| fake.count("textDocument/didOpen") == 1);
    (harness, dir)
}

fn start(name: &str, content: &str, fake: &FakeLsp) -> (Harness, PathBuf) {
    start_with_size(name, content, fake, 80, 24)
}

fn sample_hints() -> Json {
    Json::Arr(vec![
        obj! {
            "position" => obj! { "line" => 1, "character" => 9 },
            "label" => ": i32",
            "kind" => 1,
        },
        obj! {
            "position" => obj! { "line" => 1, "character" => 16 },
            "label" => vec![obj! { "value" => "a:" }],
            "kind" => 2,
            "paddingRight" => true,
        },
        obj! {
            "position" => obj! { "line" => 1, "character" => 19 },
            "label" => "b:",
            "kind" => 2,
            "paddingRight" => true,
        },
    ])
}

fn cell(h: &Harness, x: u16, y: u16) -> (String, Style) {
    let c = h.app.backend().screen.get(x, y).expect("cell");
    (c.symbol.clone(), c.style)
}

#[test]
fn capability_gating_skips_servers_without_inlay_hint_provider() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("cap_none", SAMPLE, &fake);
    h.keys(":set inlayhints<CR><Space>i");
    h.tick(200);
    assert_eq!(fake.count("textDocument/inlayHint"), 0);

    let fake_false = inlay_server(Json::Bool(false));
    let (mut h2, _) = start("cap_false", SAMPLE, &fake_false);
    h2.keys(":set inlayhints<CR>");
    h2.tick(200);
    assert_eq!(fake_false.count("textDocument/inlayHint"), 0);

    let fake_obj = inlay_server(obj! { "resolveProvider" => false });
    fake_obj.on("textDocument/inlayHint", |_| sample_hints());
    let (mut h3, _) = start("cap_obj", SAMPLE, &fake_obj);
    h3.keys(":set inlayhints<CR>");
    h3.wait_until(|h| !h.app.editor.current().1.inlay_hints.is_empty());
    assert_eq!(fake_obj.count("textDocument/inlayHint"), 1);
}

#[test]
fn set_inlayhints_forms_and_override_reset() {
    let mut h = Harness::new("|let x = 1;\n");
    assert!(!h.app.editor.config.options.inlay_hints);
    h.keys(":set inlayhints?<CR>");
    assert_eq!(h.message().as_deref(), Some("noinlayhints"));

    h.keys(":set inlayhints<CR>:set inlayhints?<CR>");
    assert!(h.app.editor.config.options.inlay_hints);
    assert_eq!(h.message().as_deref(), Some("inlayhints"));

    h.keys(":set noinlayhints<CR>:set ih?<CR>");
    assert!(!h.app.editor.config.options.inlay_hints);
    assert_eq!(h.message().as_deref(), Some("noinlayhints"));

    h.keys(":set inlayhints!<CR>");
    assert!(h.app.editor.config.options.inlay_hints);
    h.keys(":set ih!<CR>");
    assert!(!h.app.editor.config.options.inlay_hints);

    // Temporary toggle turns visibility on, and explicit :set noinlayhints clears override.
    h.keys("<Space>i");
    assert!(h.app.editor.inlay_hints_override);
    assert!(h.app.editor.inlay_hints_active());
    h.keys(":set noinlayhints<CR>");
    assert!(!h.app.editor.inlay_hints_override);
    assert!(!h.app.editor.inlay_hints_active());
}

#[test]
fn temp_toggle_key_peeks_without_changing_saved_option() {
    let fake = inlay_server(Json::Bool(true));
    fake.on("textDocument/inlayHint", |_| sample_hints());
    let (mut h, _) = start("temp_toggle", SAMPLE, &fake);
    assert!(!h.app.editor.config.options.inlay_hints);
    assert!(!h.screen().contains(": i32"));
    assert_eq!(fake.count("textDocument/inlayHint"), 0);

    // Peek on with <Space>i without changing saved option.
    h.keys("<Space>i");
    h.wait_until(|h| !h.app.editor.current().1.inlay_hints.is_empty());
    assert!(
        h.screen().contains("let x: i32 = add(a: 1, b: 2);"),
        "{}",
        h.screen()
    );
    assert!(!h.app.editor.config.options.inlay_hints);
    assert!(h.app.editor.inlay_hints_override);

    // Press <Space>i again to hide.
    h.keys("<Space>i");
    assert!(!h.screen().contains(": i32"));
    assert!(!h.app.editor.inlay_hints_override);
    assert!(!h.app.editor.config.options.inlay_hints);

    // Peek on, then dismiss with <Esc>.
    h.keys("<Space>i");
    assert!(h.screen().contains("let x: i32 = add(a: 1, b: 2);"));
    h.keys("<Esc>");
    assert!(!h.screen().contains(": i32"));
    assert!(!h.app.editor.inlay_hints_override);

    // When configured on via :set inlayhints, <Space>i temporarily hides and <Esc> restores.
    h.keys(":set inlayhints<CR>");
    assert!(h.screen().contains("let x: i32 = add(a: 1, b: 2);"));
    h.keys("<Space>i");
    assert!(!h.screen().contains(": i32"));
    assert!(h.app.editor.config.options.inlay_hints);
    h.keys("<Esc>");
    assert!(h.screen().contains("let x: i32 = add(a: 1, b: 2);"));
}

#[test]
fn stale_reply_is_dropped_after_document_version_changes() {
    let fake = inlay_server(Json::Bool(true));
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let gate_rx = Arc::new(Mutex::new(gate_rx));
    let calls = Arc::new(Mutex::new(0usize));
    let calls_cb = Arc::clone(&calls);
    fake.on("textDocument/inlayHint", move |_| {
        let n = {
            let mut c = calls_cb.lock().expect("lock");
            *c += 1;
            *c
        };
        if n == 1 {
            // Hold the first reply until the test edits the document.
            let _ = gate_rx.lock().expect("lock").recv();
            Json::Arr(vec![obj! {
                "position" => obj! { "line" => 1, "character" => 9 },
                "label" => ": STALE",
                "kind" => 1,
            }])
        } else {
            Json::Arr(vec![obj! {
                "position" => obj! { "line" => 1, "character" => 9 },
                "label" => ": FRESH",
                "kind" => 1,
            }])
        }
    });
    let (mut h, _) = start("stale_reply", SAMPLE, &fake);
    h.keys(":set inlayhints<CR>");
    h.wait_until(|_| fake.count("textDocument/inlayHint") == 1);

    // Edit the buffer while the first request is in flight -> version bumps to 2.
    h.keys("Go// edit<Esc>");
    assert!(
        h.app
            .editor
            .current()
            .1
            .lsp
            .as_ref()
            .is_some_and(|l| l.version > 1),
        "client already bumped document version"
    );

    // Release the stale v1 reply and wait until the client processes and drops it.
    gate_tx.send(()).expect("release stale reply");
    h.wait_until(|_| fake.count("textDocument/didChange") >= 1);
    h.pump();
    assert!(
        !h.screen().contains("STALE") && h.app.editor.current().1.inlay_hints.is_empty(),
        "stale reply must be dropped:\n{}",
        h.screen()
    );

    // Now advance debounce so the fresh v2 request runs and populates FRESH.
    h.tick(120);
    h.wait_until(|h| {
        h.app
            .editor
            .current()
            .1
            .inlay_hints
            .iter()
            .any(|hint| hint.label == ": FRESH")
    });
    assert!(h.screen().contains(": FRESH"), "{}", h.screen());
}

#[test]
fn filetype_change_clears_the_hints_of_the_old_server() {
    let fake = inlay_server(Json::Bool(true));
    fake.on("textDocument/inlayHint", |_| sample_hints());
    let (mut h, _) = start("filetype", SAMPLE, &fake);
    h.keys(":set inlayhints<CR>");
    h.wait_until(|h| !h.app.editor.current().1.inlay_hints.is_empty());
    // No server is configured for fish, so no new hints come.
    h.keys(":filetype fish<CR>");
    assert_eq!(h.app.editor.current().1.inlay_hints.len(), 0);
    assert!(!h.screen().contains(": i32"), "{}", h.screen());
    // The first server gets the document again and a new request.
    h.keys(":filetype detect<CR><Esc>");
    h.wait_until(|h| !h.app.editor.current().1.inlay_hints.is_empty());
    assert_eq!(fake.count("textDocument/didOpen"), 2);
}

#[test]
fn debounce_and_deduplication_on_edit_and_scroll() {
    let mut long = String::new();
    for i in 0..60 {
        let _ = writeln!(long, "let v{i} = {i};");
    }
    let fake = inlay_server(Json::Bool(true));
    fake.on("textDocument/inlayHint", |params| {
        let start = params
            .path(&["range", "start", "line"])
            .and_then(Json::as_i64)
            .unwrap_or(0);
        Json::Arr(vec![obj! {
            "position" => obj! { "line" => start, "character" => 6 },
            "label" => ": usize",
            "kind" => 1,
        }])
    });
    let (mut h, _) = start_with_size("debounce_scroll", &long, &fake, 60, 12);
    h.keys(":set inlayhints<CR>");
    h.wait_until(|h| !h.app.editor.current().1.inlay_hints.is_empty());
    assert!(h.screen().contains(": usize"), "{}", h.screen());
    assert_eq!(fake.count("textDocument/inlayHint"), 1);

    // Moving within the same visible viewport sends no new requests.
    h.keys("jjllw");
    h.tick(200);
    assert_eq!(
        fake.count("textDocument/inlayHint"),
        1,
        "deduplicated on same visible range"
    );

    // Rapid edits debounce into one request after 100 ms.
    h.keys("ix<Esc>");
    h.tick(50);
    h.keys("iy<Esc>");
    h.tick(50);
    assert_eq!(
        fake.count("textDocument/inlayHint"),
        1,
        "debounced before 100 ms elapse after last edit"
    );
    h.tick(60);
    h.wait_until(|_| fake.count("textDocument/inlayHint") == 2);

    // Scrolling to the bottom debounces and requests the new visible line range.
    h.keys("G");
    assert_eq!(fake.count("textDocument/inlayHint"), 2);
    h.tick(110);
    h.wait_until(|_| fake.count("textDocument/inlayHint") == 3);
    let last_msg = fake
        .messages("textDocument/inlayHint")
        .pop()
        .expect("third request");
    let start_line = last_msg
        .path(&["params", "range", "start", "line"])
        .and_then(Json::as_i64)
        .unwrap_or(0);
    assert!(
        start_line > 40,
        "request range moved with scroll: start_line={start_line}"
    );
}

#[test]
fn inline_render_styles_highlights_and_cursor_alignment() {
    let fake = inlay_server(Json::Bool(true));
    fake.on("textDocument/inlayHint", |_| sample_hints());
    let (mut h, _) = start("render_align", SAMPLE, &fake);
    h.keys(":set inlayhints<CR>");
    h.wait_until(|h| h.app.editor.current().1.inlay_hints.len() == 3);
    assert!(
        h.screen().contains("let x: i32 = add(a: 1, b: 2);"),
        "{}",
        h.screen()
    );

    let theme = h.app.editor.config.theme.clone();
    let row = 1u16;
    let line_text = h.screen().lines().nth(1).expect("line 2").to_string();
    let body_start = line_text.find("let x").expect("let x");
    let bx = u16::try_from(body_start).expect("u16");

    // Syntax highlight on `let` and muted italic style on `: i32` and `a: `.
    assert_eq!(cell(&h, bx, row).1.fg, theme.get("keyword").fg, "`let`");
    let hint_x = bx + 5; // right after "let x"
    assert_eq!(cell(&h, hint_x, row).0, ":");
    assert_eq!(cell(&h, hint_x, row).1.fg, theme.inlay_hint.fg);
    assert!(cell(&h, hint_x, row).1.mods.contains(Modifiers::ITALIC));

    // `1` sits after "let x: i32 = add(a: " (20 cells from "let").
    let one_x = bx + 20;
    assert_eq!(cell(&h, one_x, row).0, "1");
    assert_eq!(cell(&h, one_x, row).1.fg, theme.get("number").fg);

    // Cursor alignment: on `x`, then `l` jumps past `: i32` onto `' '`, then onto `1` and `2`.
    h.keys("2G0fx");
    let (cx, cy) = h.app.backend().cursor.pos.expect("cursor");
    assert_eq!(cell(&h, cx, cy).0, "x");
    h.keys("l");
    let (cx, cy) = h.app.backend().cursor.pos.expect("cursor");
    assert_eq!(cx, bx + 10, "cursor jumped over `: i32` onto space");
    assert_eq!(cell(&h, cx, cy).0, " ");
    h.keys("f1");
    let (cx, cy) = h.app.backend().cursor.pos.expect("cursor");
    assert_eq!(cx, one_x, "cursor sits on `1` after `a: `");
    assert_eq!(cell(&h, cx, cy).0, "1");
    h.keys("f2");
    let (cx, cy) = h.app.backend().cursor.pos.expect("cursor");
    assert_eq!(cell(&h, cx, cy).0, "2");

    // `:set list` must not turn spaces inside virtual hints into `·`.
    h.keys(":set list<CR>");
    assert_eq!(cell(&h, hint_x + 1, row).0, " ");
    assert_eq!(cell(&h, bx + 10, row).0, "·", "real space is still `·`");

    // Search match on `x =` highlights real chars only, leaving `: i32` untouched.
    h.keys(":set nolist<CR>/x =<CR>");
    assert_eq!(cell(&h, bx + 4, row).1.bg, theme.search_match.bg);
    assert_ne!(
        cell(&h, hint_x, row).1.bg,
        theme.search_match.bg,
        "search highlight does not bleed into hint"
    );
    assert_eq!(cell(&h, bx + 11, row).1.bg, theme.search_match.bg);
}

#[test]
fn horizontal_scroll_and_soft_wrap_with_inlay_hints() {
    let fake = inlay_server(Json::Bool(true));
    fake.on("textDocument/inlayHint", |_| sample_hints());
    let (mut h, _) = start_with_size("scroll_wrap", SAMPLE, &fake, 24, 8);
    h.keys(":set inlayhints<CR>");
    h.wait_until(|h| !h.app.editor.current().1.inlay_hints.is_empty());

    // Horizontal scroll: jumping to end of line 2 scrolls left_col and aligns cursor on `;`.
    h.keys("2G$");
    assert!(
        h.app.editor.current().0.left_col > 0,
        "hints pushed line past viewport, requiring horizontal scroll"
    );
    let (cx, cy) = h.app.backend().cursor.pos.expect("cursor");
    assert_eq!(cell(&h, cx, cy).0, ";");

    // Soft-wrap: line 2 wraps across 2 screen rows and cursor lands on `;` on row 2.
    h.keys(":set wrap<CR>");
    let (cx, cy) = h.app.backend().cursor.pos.expect("cursor");
    assert_eq!(cy, 2, "cursor wrapped onto second subrow of line 2");
    assert_eq!(cell(&h, cx, cy).0, ";");
    assert!(
        h.screen().contains("b: 2);"),
        "wrapped tail contains second hint:\n{}",
        h.screen()
    );
}

#[test]
fn server_inlay_hint_refresh_re_requests_hints() {
    let fake = inlay_server(Json::Bool(true));
    let count = Arc::new(Mutex::new(0usize));
    let count_cb = Arc::clone(&count);
    fake.on("textDocument/inlayHint", move |_| {
        let n = {
            let mut c = count_cb.lock().expect("lock");
            *c += 1;
            *c
        };
        let label = if n == 1 { ": First" } else { ": Second" };
        Json::Arr(vec![obj! {
            "position" => obj! { "line" => 1, "character" => 9 },
            "label" => label,
            "kind" => 1,
        }])
    });
    let (mut h, _) = start("refresh", SAMPLE, &fake);
    h.keys(":set inlayhints<CR>");
    h.wait_until(|h| {
        h.app
            .editor
            .current()
            .1
            .inlay_hints
            .iter()
            .any(|hint| hint.label == ": First")
    });
    assert!(h.screen().contains(": First"), "{}", h.screen());

    // Server sends workspace/inlayHint/refresh.
    fake.send(&obj! {
        "jsonrpc" => "2.0",
        "id" => 99,
        "method" => "workspace/inlayHint/refresh",
    });
    h.wait_until(|h| {
        h.app
            .editor
            .current()
            .1
            .inlay_hints
            .iter()
            .any(|hint| hint.label == ": Second")
    });
    assert!(h.screen().contains(": Second"), "{}", h.screen());
}

#[test]
fn p3_inlay_hints_snapshot() {
    let fake = inlay_server(Json::Bool(true));
    fake.on("textDocument/inlayHint", |_| sample_hints());
    let (mut h, _) = start_with_size("snapshot", SAMPLE, &fake, 64, 10);
    h.app.editor.current_mut().1.git_branch = None;
    h.keys("2Gf1<Space>i");
    h.wait_until(|h| h.app.editor.current().1.inlay_hints.len() == 3);
    assert!(
        h.screen().contains("let x: i32 = add(a: 1, b: 2);"),
        "{}",
        h.screen()
    );
    h.assert_screen("p3_inlay_hints");
}
