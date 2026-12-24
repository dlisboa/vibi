//! LSP features against the fake server: goto, references and the
//! quickfix list, hover, rename, code actions, formatting, completion
//! and signature help.

use std::fs;
use std::path::{Path, PathBuf};

use vibi::lsp::json::Json;
use vibi::obj;
use vibi::testing::fake_lsp::FakeLsp;
use vibi::testing::harness::Harness;
use vibi::ui::style::Style;

const MAIN: &str = "fn main() {\n    let x = 1;\n}\n";
const LIB: &str = "pub fn x() {}\n";

/// A new Cargo project with `.git`, `src/main.rs` and `src/lib.rs`
/// under the temp directory. It has its own `.git`, so its project root
/// is not the repository of vibi.
fn project(name: &str) -> PathBuf {
    let base = fs::canonicalize(std::env::temp_dir()).expect("the temp directory");
    let dir = base.join(format!("vibi-lsp-features-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).expect("create the project");
    fs::create_dir_all(dir.join(".git")).expect("create .git");
    fs::write(dir.join("Cargo.toml"), "[package]\n").expect("write Cargo.toml");
    fs::write(dir.join("src/main.rs"), MAIN).expect("write main.rs");
    fs::write(dir.join("src/lib.rs"), LIB).expect("write lib.rs");
    dir
}

/// A harness with `src/main.rs` open, after `didOpen`.
fn start(name: &str, fake: &FakeLsp) -> (Harness, PathBuf) {
    let dir = project(name);
    let mut h = Harness::with_lsp(fake.spawner());
    h.keys(&format!(":e {}<CR>", dir.join("src/main.rs").display()));
    h.wait_until(|_| fake.count("textDocument/didOpen") == 1);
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

fn location(uri: &str, l1: i64, c1: i64, l2: i64, c2: i64) -> Json {
    obj! { "uri" => uri, "range" => range(l1, c1, l2, c2) }
}

fn edit(l1: i64, c1: i64, l2: i64, c2: i64, text: &str) -> Json {
    obj! { "range" => range(l1, c1, l2, c2), "newText" => text }
}

fn cursor(h: &Harness) -> usize {
    h.app.editor.current().0.cursors.primary().pos
}

fn current_name(h: &Harness) -> String {
    h.app.editor.current().1.display_name()
}

#[test]
fn gd_jumps_single() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("lspf_gd", &fake);
    let main = uri(&dir, "main.rs");
    fake.on("textDocument/definition", move |_| {
        location(&main, 0, 3, 0, 7)
    });
    h.keys("jwgd");
    h.wait_until(|h| cursor(h) == 3);
    let params = &fake.messages("textDocument/definition")[0];
    assert_eq!(params.path(&["params", "position"]), Some(&pos(1, 4)));
    h.keys("<C-o>");
    assert_eq!(cursor(&h), 16);
}

#[test]
fn gd_centers_the_definition() {
    let fake = FakeLsp::new();
    let dir = project("lspf_gd_center");
    let long = "line\n".repeat(200);
    fs::write(dir.join("src/main.rs"), &long).expect("write main.rs");
    let mut h = Harness::with_lsp(fake.spawner());
    h.keys(&format!(":e {}<CR>", dir.join("src/main.rs").display()));
    h.wait_until(|_| fake.count("textDocument/didOpen") == 1);
    let main = uri(&dir, "main.rs");
    fake.on("textDocument/definition", move |_| {
        location(&main, 100, 0, 100, 4)
    });
    h.keys("gd");
    h.wait_until(|h| h.app.editor.current().1.text.char_to_line(cursor(h)) == 100);
    h.app.render().expect("render");
    let view = h.app.editor.current().0;
    let rows = usize::from(view.text_area().h);
    assert_eq!(view.top_line, 100 - (rows - 1) / 2);
}

#[test]
fn gd_centers_in_another_file() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("lspf_gd_center_file", &fake);
    fs::write(dir.join("src/lib.rs"), "line\n".repeat(200)).expect("write lib.rs");
    let lib = uri(&dir, "lib.rs");
    fake.on("textDocument/definition", move |_| {
        location(&lib, 100, 0, 100, 4)
    });
    h.keys("gd");
    h.wait_until(|h| current_name(h).ends_with("lib.rs"));
    h.app.render().expect("render");
    let view = h.app.editor.current().0;
    let rows = usize::from(view.text_area().h);
    assert_eq!(view.top_line, 100 - (rows - 1) / 2);
}

#[test]
fn gd_with_several_definitions_opens_a_picker() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("lspf_gd_many", &fake);
    let (main, lib) = (uri(&dir, "main.rs"), uri(&dir, "lib.rs"));
    fake.on("textDocument/definition", move |_| {
        Json::Arr(vec![
            location(&main, 1, 8, 1, 9),
            location(&lib, 0, 7, 0, 8),
        ])
    });
    h.keys("gd");
    h.wait_until(|h| h.app.layers.has("picker"));
    let screen = h.screen();
    assert!(screen.contains("definitions"), "{screen}");
    assert!(screen.contains("src/main.rs:2:9"), "{screen}");
    assert!(screen.contains("src/lib.rs:1:8"), "{screen}");
    assert_eq!(h.app.editor.quickfix.items.len(), 2);
    h.keys("<C-n><CR>");
    assert!(current_name(&h).ends_with("lib.rs"));
    assert_eq!(cursor(&h), 7);
}

#[test]
fn gd_opens_other_file() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("lspf_gd_file", &fake);
    let lib = uri(&dir, "lib.rs");
    fake.on("textDocument/implementation", move |_| {
        Json::Arr(vec![obj! { "targetUri" => lib.as_str(), "targetSelectionRange" => range(0, 7, 0, 8), "targetRange" => range(0, 0, 0, 13) }])
    });
    h.keys("gI");
    h.wait_until(|h| current_name(h).ends_with("lib.rs"));
    assert_eq!(cursor(&h), 7);
}

#[test]
fn gr_opens_a_picker_and_fills_quickfix() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("lspf_gr", &fake);
    let (main, lib) = (uri(&dir, "main.rs"), uri(&dir, "lib.rs"));
    fake.on("textDocument/references", move |_| {
        Json::Arr(vec![
            location(&main, 1, 8, 1, 9),
            location(&lib, 0, 7, 0, 8),
        ])
    });
    h.keys("gr");
    h.wait_until(|h| h.app.layers.has("picker"));
    assert_eq!(h.app.editor.quickfix.items.len(), 2, "for :cnext");
    assert_eq!(cursor(&h), 0, "the picker does not jump yet");
    // Each row is `path:line:col text`, relative to the project root.
    let screen = h.screen();
    assert!(screen.contains("src/main.rs:2:9"), "{screen}");
    assert!(screen.contains("src/lib.rs:1:8"), "{screen}");
    h.keys("<CR>");
    assert!(!h.app.layers.has("picker"));
    assert_eq!(cursor(&h), 20, "the first item");
    h.keys("<C-o>");
    assert_eq!(cursor(&h), 0, "the jump list has the old place");
    h.keys("]q");
    assert!(current_name(&h).ends_with("lib.rs"));
    assert_eq!(cursor(&h), 7);
    h.keys("[q");
    assert_eq!(cursor(&h), 20);
    h.keys(":copen<CR>");
    assert_eq!(
        h.message().as_deref(),
        Some("E492: Not an editor command: copen"),
        ":copen is hidden"
    );
}

/// A hover reply in the shape that rust-analyzer sends.
const RA_HOVER: &str = "```rust\nvibi::config\n```\n\n```rust\npub struct Config {\n    pub options: Options,\n    pub theme: Theme,\n    pub keys: Keymaps,\n    pub lsp: LspConfig,\n}\n```\n\n---\n\nAll configuration.";

/// A harness that shows the `RA_HOVER` popup.
fn ra_hover(name: &str) -> Harness {
    let fake = FakeLsp::new();
    let (mut h, _) = start(name, &fake);
    fake.on("textDocument/hover", |_| {
        obj! { "contents" => obj! { "kind" => "markdown", "value" => RA_HOVER } }
    });
    // The branch name differs between checkouts. Keep it off the snapshot.
    h.app.editor.current_mut().1.git_branch = None;
    h.keys("K");
    h.wait_until(|h| h.app.layers.has("hover"));
    h
}

/// The row and column of the first `needle` on the screen.
fn find(h: &Harness, needle: &str) -> (u16, u16) {
    let screen = h.screen();
    let (y, row) = screen
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains(needle))
        .unwrap_or_else(|| panic!("{needle:?} is on the screen:\n{screen}"));
    let x = row[..row.find(needle).expect("found")].chars().count();
    (u16::try_from(y).expect("y"), u16::try_from(x).expect("x"))
}

fn cell(h: &Harness, x: u16, y: u16) -> (String, Style) {
    let c = h.app.backend().screen.get(x, y).expect("a cell");
    (c.symbol.clone(), c.style)
}

#[test]
fn p3_hover_markdown_snapshot() {
    let h = ra_hover("lspf_hover_md");
    h.assert_screen("p3_hover_markdown");
}

#[test]
fn hover_highlights_code_and_keeps_its_indent() {
    let h = ra_hover("lspf_hover_hl");
    let theme = &h.app.editor.config.theme;
    let (y, x) = find(&h, "pub struct Config");
    assert_eq!(cell(&h, x, y).1.fg, theme.get("keyword").fg, "`pub`");
    assert_eq!(cell(&h, x + 4, y).1.fg, theme.get("keyword").fg, "`struct`");
    let (fy, fx) = find(&h, "pub options");
    assert_eq!((fy, fx), (y + 1, x + 4), "the field keeps its indent");
    let (py, px) = find(&h, "vibi::config");
    assert!(py < y && px == x, "the path line is above the code");
    // The editor colors `::` in a path but not the module names.
    let sep = cell(&h, px + 4, py);
    assert_eq!(sep.0, ":");
    assert_ne!(sep.1.fg, theme.popup.fg, "the path is highlighted as Rust");
}

#[test]
fn hover_rule_spans_the_popup() {
    let h = ra_hover("lspf_hover_rule");
    let theme = &h.app.editor.config.theme;
    let (y, border_x) = find(&h, "│ ─");
    let x = border_x + 2;
    let (_, text_x) = find(&h, "pub struct Config");
    assert_eq!(x, text_x, "one blank column after the left border");
    assert_eq!(cell(&h, x - 1, y).0, " ");
    assert_eq!(cell(&h, x - 2, y).0, "│");
    let mut right = x;
    while cell(&h, right, y).0 == "─" {
        assert_eq!(cell(&h, right, y).1.fg, theme.popup_border.fg);
        right += 1;
    }
    assert_eq!(cell(&h, right, y).0, " ", "one blank column at the right");
    assert_eq!(cell(&h, right + 1, y).0, "│");
    assert!(!h.screen().contains("---"), "{}", h.screen());
}

#[test]
fn hover_cuts_a_long_code_line_at_the_max_width() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lspf_hover_long", &fake);
    fake.on("textDocument/hover", |_| {
        let value = format!("```rust\nfn f({}) {{}}\n```", "a: u8, ".repeat(20));
        obj! { "contents" => obj! { "kind" => "markdown", "value" => value } }
    });
    h.keys("K");
    h.wait_until(|h| h.app.layers.has("hover"));
    let screen = h.screen();
    let top = screen.lines().find(|l| l.contains('╭')).expect("a border");
    let width = top.chars().skip_while(|&c| c != '╭').count();
    assert_eq!(
        width,
        72 + 4,
        "MAX_WIDTH text cells, padding and border:\n{screen}"
    );
}

#[test]
fn hover_popup_text() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lspf_hover", &fake);
    fake.on("textDocument/hover", |_| {
        let value = "```rust\nfn main()\n```\n---\nThe entry point.";
        obj! { "contents" => obj! { "kind" => "markdown", "value" => value } }
    });
    h.keys("K");
    h.wait_until(|h| h.app.layers.has("hover"));
    let screen = h.screen();
    assert!(screen.contains("fn main()"), "{screen}");
    assert!(screen.contains("The entry point."), "{screen}");
    assert!(!screen.contains("```"), "{screen}");
    h.keys("j");
    assert!(!h.app.layers.has("hover"));
    assert_eq!(cursor(&h), 12, "the key goes on");
}

#[test]
fn rename_applies_workspace_edit_two_files() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("lspf_rename", &fake);
    let (main, lib) = (uri(&dir, "main.rs"), uri(&dir, "lib.rs"));
    fake.on("textDocument/rename", move |p| {
        let name = p
            .get("newName")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        let mut changes = obj! {};
        changes.set(&main, vec![edit(1, 8, 1, 9, &name)]);
        changes.set(&lib, vec![edit(0, 7, 0, 8, &name)]);
        obj! { "changes" => changes }
    });
    h.keys("jw<Space>r");
    assert!(h.screen().contains("rename: let"), "{}", h.screen());
    h.keys("<C-u>count<CR>");
    h.wait_until(|h| h.text().contains("count"));
    assert_eq!(h.text(), "fn main() {\n    let count = 1;\n}\n");
    let lib_doc = h
        .app
        .editor
        .docs
        .values()
        .find(|d| d.display_name().ends_with("lib.rs"));
    assert_eq!(
        lib_doc.map(|d| d.text.to_string()),
        Some("pub fn count() {}\n".into())
    );
    assert!(lib_doc.is_some_and(vibi::editor::document::Document::is_modified));
}

#[test]
fn code_action_apply() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("lspf_action", &fake);
    let main = uri(&dir, "main.rs");
    fake.on("textDocument/codeAction", move |_| {
        let mut changes = obj! {};
        changes.set(&main, vec![edit(1, 8, 1, 9, "_x")]);
        let cmd = obj! { "title" => "Run it", "command" => "demo.run" };
        Json::Arr(vec![
            obj! { "title" => "Prefix with _", "edit" => obj! { "changes" => changes } },
            cmd,
        ])
    });
    h.keys("jw<Space>a");
    h.wait_until(|h| h.app.layers.has("menu"));
    assert!(h.screen().contains("1. Prefix with _"), "{}", h.screen());
    assert!(h.screen().contains("2. Run it"));
    h.keys("1");
    assert!(!h.app.layers.has("menu"));
    assert_eq!(h.text(), "fn main() {\n    let _x = 1;\n}\n");
    h.keys("<Space>a");
    h.wait_until(|h| h.app.layers.has("menu"));
    h.keys("j<CR>");
    h.wait_until(|_| fake.count("workspace/executeCommand") == 1);
}

#[test]
fn code_action_without_an_edit_is_resolved_first() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("lspf_resolve", &fake);
    let main = uri(&dir, "main.rs");
    let action = obj! { "title" => "Prefix with _", "data" => 7 };
    let picked = action.clone();
    fake.on("textDocument/codeAction", move |_| {
        Json::Arr(vec![action.clone()])
    });
    fake.on("codeAction/resolve", move |params| {
        let mut changes = obj! {};
        changes.set(&main, vec![edit(1, 8, 1, 9, "_x")]);
        let mut resolved = params.clone();
        resolved.set("edit", obj! { "changes" => changes });
        resolved.set("command", obj! { "title" => "t", "command" => "demo.run" });
        resolved
    });
    h.keys("jw<Space>a");
    h.wait_until(|h| h.app.layers.has("menu"));
    h.keys("1");
    h.wait_until(|h| h.text() == "fn main() {\n    let _x = 1;\n}\n");
    assert_eq!(h.message().as_deref(), Some("Changed 1 file(s)"));
    let sent = &fake.messages("codeAction/resolve")[0];
    assert_eq!(sent.get("params"), Some(&picked));
    h.wait_until(|_| fake.count("workspace/executeCommand") == 1);
    let sent = &fake.messages("workspace/executeCommand")[0];
    let params = obj! { "command" => "demo.run", "arguments" => Json::Arr(Vec::new()) };
    assert_eq!(sent.get("params"), Some(&params));
}

#[test]
fn format_whole_buffer() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lspf_format", &fake);
    fake.on("textDocument/formatting", |_| {
        Json::Arr(vec![edit(1, 0, 1, 4, "  ")])
    });
    h.keys(":format<CR>");
    h.wait_until(|h| h.text().contains("\n  let"));
    let msg = &fake.messages("textDocument/formatting")[0];
    assert_eq!(
        msg.path(&["params", "options", "tabSize"])
            .and_then(Json::as_i64),
        Some(4)
    );
    h.keys("u");
    assert_eq!(h.text(), MAIN);
}

#[test]
fn format_reply_for_an_old_text_is_dropped() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lspf_format_stale", &fake);
    let (edited, wait) = std::sync::mpsc::channel::<()>();
    fake.on("textDocument/formatting", move |_| {
        wait.recv().expect("the test edits the text");
        Json::Arr(vec![edit(1, 0, 1, 4, "  ")])
    });
    h.keys(":format<CR>x");
    edited.send(()).expect("the fake server waits");
    h.wait_until(|h| h.message().as_deref() == Some("The text changed: format again"));
    assert_eq!(h.text(), &MAIN[1..]);
}

#[test]
fn gq_formats_with_server_when_range_formatting_is_supported() {
    let fake = range_formatting_server();
    let (mut h, _) = start("lspf_gq_range", &fake);
    fake.on("textDocument/rangeFormatting", |_| {
        Json::Arr(vec![edit(1, 0, 1, 4, "  ")])
    });
    h.keys("jgqq");
    h.wait_until(|h| h.text().contains("\n  let"));
    assert_eq!(fake.messages("textDocument/rangeFormatting").len(), 1);
    h.keys("u");
    assert_eq!(h.text(), MAIN);
}

#[test]
fn gq_reflows_when_server_cannot_format_a_range() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lspf_gq_fallback", &fake);
    h.keys("O// alpha beta gamma delta<Esc>:set tw=16<CR>gqq");
    assert!(
        h.text().starts_with("// alpha beta\n// gamma delta\n"),
        "{:?}",
        h.text()
    );
    assert_eq!(fake.messages("textDocument/rangeFormatting").len(), 0);
    let message = h.message().unwrap_or_default();
    assert!(!message.contains("cannot"), "no error: {message}");
}

/// A fake that tells the client it can format a range.
fn range_formatting_server() -> FakeLsp {
    let fake = FakeLsp::new();
    fake.on("initialize", |_| {
        obj! {
            "capabilities" => obj! {
                "positionEncoding" => "utf-32",
                "textDocumentSync" => 2,
                "documentRangeFormattingProvider" => true,
            },
        }
    });
    fake
}

#[test]
fn equal_formats_the_lines_with_the_server() {
    let fake = range_formatting_server();
    let (mut h, _) = start("lspf_equal", &fake);
    fake.on("textDocument/rangeFormatting", |_| {
        Json::Arr(vec![edit(1, 0, 1, 4, "  ")])
    });
    h.keys("j==");
    h.wait_until(|h| h.text().contains("\n  let"));
    let msg = &fake.messages("textDocument/rangeFormatting")[0];
    assert_eq!(
        msg.path(&["params", "range", "start", "line"])
            .and_then(Json::as_i64),
        Some(1)
    );
    assert_eq!(
        msg.path(&["params", "range", "end", "line"])
            .and_then(Json::as_i64),
        Some(2)
    );
    h.keys("u");
    assert_eq!(h.text(), MAIN, "one undo step");
}

#[test]
fn equal_sets_the_indent_when_the_server_cannot_format_a_range() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lspf_equal_plain", &fake);
    h.keys("j<<");
    assert_eq!(h.text(), "fn main() {\nlet x = 1;\n}\n");
    h.keys("==");
    assert_eq!(
        h.text(),
        MAIN,
        "block-aware fallback restores indent inside the braces"
    );
    assert_eq!(fake.messages("textDocument/rangeFormatting").len(), 0);
    let message = h.message().unwrap_or_default();
    assert!(!message.contains("cannot"), "no error: {message}");
}

/// Answer completion with `println!` and `print!`, replacing the word
/// before the cursor.
fn complete_print(fake: &FakeLsp, additional: bool) {
    fake.on("textDocument/completion", move |p| {
        let line = p
            .path(&["position", "line"])
            .and_then(Json::as_i64)
            .unwrap_or(0);
        let ch = p
            .path(&["position", "character"])
            .and_then(Json::as_i64)
            .unwrap_or(0);
        let mut first =
            obj! { "label" => "println!", "textEdit" => edit(line, 0, line, ch, "println!(\"\")") };
        if additional {
            first.set(
                "additionalTextEdits",
                vec![edit(0, 0, 0, 0, "use std::fmt;\n")],
            );
        }
        let items = vec![
            first,
            obj! { "label" => "print!" },
            obj! { "label" => "other" },
        ];
        obj! { "isIncomplete" => false, "items" => items }
    });
}

#[test]
fn completion_accept_applies_text_edit() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lspf_complete", &fake);
    complete_print(&fake, false);
    h.keys("Gopr");
    h.wait_until(|h| h.app.layers.has("menu"));
    let screen = h.screen();
    assert!(
        screen.contains("println!") && screen.contains("print!"),
        "{screen}"
    );
    assert!(
        !screen.contains("other"),
        "filtered by the prefix: {screen}"
    );
    h.keys("<CR><Esc>");
    assert_eq!(h.text(), format!("{MAIN}println!(\"\")\n"));
    h.keys("u");
    assert_eq!(h.text(), MAIN);
}

#[test]
fn completion_select_with_ctrl_n() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lspf_complete_n", &fake);
    complete_print(&fake, false);
    h.keys("Go<C-x><C-o>");
    h.wait_until(|h| h.app.layers.has("menu"));
    h.keys("<C-n><CR><Esc>");
    assert_eq!(h.text(), format!("{MAIN}print!\n"));
}

#[test]
fn completion_additional_edits() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lspf_complete_add", &fake);
    complete_print(&fake, true);
    h.keys("Gopr");
    h.wait_until(|h| h.app.layers.has("menu"));
    h.keys("<CR><Esc>");
    assert_eq!(h.text(), format!("use std::fmt;\n{MAIN}println!(\"\")\n"));
}

#[test]
fn signature_help_message() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lspf_signature", &fake);
    fake.on("textDocument/signatureHelp", |_| {
        obj! { "signatures" => vec![obj! { "label" => "fn add(a: i32, b: i32) -> i32" }], "activeSignature" => 0 }
    });
    h.keys("A<C-k>");
    h.wait_until(|h| h.message().is_some_and(|m| m.contains("fn add")));
    assert!(!h.app.layers.has("hover"), "no documentation, no popup");
}

#[test]
fn signature_help_with_documentation_opens_a_popup() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lspf_signature_doc", &fake);
    fake.on("textDocument/signatureHelp", |_| {
        let first = obj! { "label" => "fn add(a: i32) -> i32" };
        let doc = obj! { "kind" => "markdown", "value" => "Adds two numbers." };
        let second = obj! { "label" => "fn add(a: i32, b: i32) -> i32", "documentation" => doc };
        obj! { "signatures" => vec![first, second], "activeSignature" => 1 }
    });
    h.keys("A<C-k>");
    h.wait_until(|h| h.app.layers.has("hover"));
    assert_eq!(
        h.message().as_deref(),
        Some("fn add(a: i32, b: i32) -> i32")
    );
    assert!(h.screen().contains("Adds two numbers."), "{}", h.screen());
}

#[test]
fn no_server_messages_gracefully() {
    let mut h = Harness::new("a|bc");
    for keys in ["gd", "gr", "K", "<Space>r", "<Space>a", ":format<CR>"] {
        h.keys(keys);
        assert_eq!(
            h.message().as_deref(),
            Some("No language server for this buffer"),
            "{keys}"
        );
        h.keys("<Esc>");
    }
}

#[test]
fn completion_reply_for_an_old_word_asks_again() {
    let fake = FakeLsp::new();
    let (mut h, _) = start("lspf_complete_stale", &fake);
    fake.on("textDocument/completion", |_| {
        Json::Arr(vec![obj! { "label" => "sum" }])
    });
    h.keys("Golet z = su");
    h.wait_until(|h| h.app.layers.has("menu"));
    assert_eq!(fake.count("textDocument/completion"), 2);
    h.keys("<CR><Esc>");
    assert!(h.text().ends_with("let z = sum\n"), "{}", h.text());
}
