//! Format on save and external CLI formatters.
//!
//! Tests run real commands (`tr`, `sh`) via `FormatterSpec` and mock LSP
//! formatting via `FakeLsp`.

use std::fs;
use std::path::{Path, PathBuf};

use vibi::config::formatter::FormatterSpec;
use vibi::lsp::json::Json;
use vibi::obj;
use vibi::testing::fake_lsp::FakeLsp;
use vibi::testing::harness::Harness;

/// A new, empty directory with `.git` and `Cargo.toml` under temp dir.
fn project(name: &str) -> PathBuf {
    let base = fs::canonicalize(std::env::temp_dir()).expect("the temp directory");
    let dir = base.join(format!("vibi-format-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).expect("create src");
    fs::create_dir_all(dir.join(".git")).expect("create .git");
    fs::write(dir.join("Cargo.toml"), "[package]\n").expect("write Cargo.toml");
    dir
}

/// Write `src/main.rs` and open it in a harness with `formatters`.
fn open_rust(name: &str, content: &str, formatters: Vec<FormatterSpec>) -> (Harness, PathBuf) {
    let dir = project(name);
    let path = dir.join("src/main.rs");
    fs::write(&path, content).expect("write main.rs");
    let mut h = Harness::new("");
    h.app.editor.config.formatters = formatters;
    h.keys(&format!(":e {}<CR>", path.display()));
    (h, path)
}

/// Open `src/main.rs` in a harness with `FakeLsp` after `didOpen`.
fn open_rust_lsp(
    name: &str,
    content: &str,
    fake: &FakeLsp,
    formatters: Vec<FormatterSpec>,
) -> (Harness, PathBuf) {
    let dir = project(name);
    let path = dir.join("src/main.rs");
    fs::write(&path, content).expect("write main.rs");
    let mut h = Harness::with_lsp(fake.spawner());
    h.app.editor.config.formatters = formatters;
    h.keys(&format!(":e {}<CR>", path.display()));
    h.wait_until(|_| fake.count("textDocument/didOpen") == 1);
    (h, path)
}

fn edit(l1: i64, c1: i64, l2: i64, c2: i64, text: &str) -> Json {
    let start = obj! { "line" => l1, "character" => c1 };
    let end = obj! { "line" => l2, "character" => c2 };
    obj! { "range" => obj! { "start" => start, "end" => end }, "newText" => text }
}

fn upper_rust() -> FormatterSpec {
    FormatterSpec::new(&["rust"], &["tr", "a-z", "A-Z"])
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).expect("read file")
}

#[test]
fn set_autoformat_forms() {
    let mut h = Harness::new("|hello\n");
    assert!(!h.app.editor.config.options.auto_format);

    h.keys(":set autoformat?<CR>");
    assert_eq!(h.message().as_deref(), Some("noautoformat"));

    h.keys(":set autoformat<CR>");
    assert!(h.app.editor.config.options.auto_format);
    h.keys(":set af?<CR>");
    assert_eq!(h.message().as_deref(), Some("autoformat"));

    h.keys(":set noautoformat<CR>");
    assert!(!h.app.editor.config.options.auto_format);

    h.keys(":set autoformat!<CR>");
    assert!(h.app.editor.config.options.auto_format);

    h.keys(":set invaf<CR>");
    assert!(!h.app.editor.config.options.auto_format);
}

#[test]
fn external_formatter_formats_buffer_as_one_undo_step() {
    let (mut h, _) = open_rust("ext_ok", "fn main() {}\n", vec![upper_rust()]);
    h.keys(":format<CR>");
    assert_eq!(h.text(), "FN MAIN() {}\n");
    assert!(h.app.editor.current().1.is_modified());

    h.keys("u");
    assert_eq!(h.text(), "fn main() {}\n", "one undo step restores text");
    assert!(!h.app.editor.current().1.is_modified());
}

#[test]
fn external_formatter_noop_does_not_mark_modified() {
    let (mut h, _) = open_rust("ext_noop", "FN MAIN() {}\n", vec![upper_rust()]);
    h.keys(":fmt<CR>");
    assert_eq!(h.text(), "FN MAIN() {}\n");
    assert!(
        !h.app.editor.current().1.is_modified(),
        "identical output pushes no undo step"
    );
}

#[test]
fn external_formatter_nonzero_exit_keeps_buffer_and_shows_stderr() {
    let failing = FormatterSpec::new(&["rust"], &["sh", "-c", "echo 'syntax broken' >&2; exit 2"]);
    let (mut h, _) = open_rust("ext_fail", "fn main() {}\n", vec![failing]);
    h.keys(":format<CR>");
    assert_eq!(h.text(), "fn main() {}\n", "buffer stays intact");
    assert!(!h.app.editor.current().1.is_modified());
    assert!(
        h.message().is_some_and(|m| m.contains("syntax broken")),
        "{:?}",
        h.message()
    );
}

#[test]
fn external_formatter_missing_program_reports_error() {
    let missing = FormatterSpec::new(&["rust"], &["vibi-no-such-formatter-bin"]);
    let (mut h, _) = open_rust("ext_missing", "fn main() {}\n", vec![missing]);
    h.keys(":format<CR>");
    assert_eq!(h.text(), "fn main() {}\n");
    assert!(
        h.message()
            .is_some_and(|m| m.contains("vibi-no-such-formatter-bin")),
        "{:?}",
        h.message()
    );
}

#[test]
fn external_formatter_with_gq_range() {
    let (mut h, _) = open_rust("ext_gq", "one\ntwo\nthree\n", vec![upper_rust()]);
    h.keys("jgqq");
    assert_eq!(h.text(), "one\nTWO\nthree\n");
    h.keys("u");
    assert_eq!(h.text(), "one\ntwo\nthree\n");
}

#[test]
fn external_formatter_preferred_over_lsp() {
    let fake = FakeLsp::new();
    fake.on("textDocument/formatting", |_| {
        Json::Arr(vec![edit(0, 0, 0, 2, "LSP")])
    });
    let (mut h, _) = open_rust_lsp("ext_over_lsp", "fn main() {}\n", &fake, vec![upper_rust()]);
    h.keys(":format<CR>");
    assert_eq!(h.text(), "FN MAIN() {}\n");
    assert_eq!(
        fake.count("textDocument/formatting"),
        0,
        "external formatter runs instead of LSP"
    );
}

#[test]
fn external_formatter_expands_filepath_placeholder() {
    let spec = FormatterSpec::new(
        &["rust"],
        &[
            "sh",
            "-c",
            "printf '// %s\\n' \"$1\"; cat",
            "_",
            "{filename}",
        ],
    );
    let (mut h, _) = open_rust("ext_placeholder", "fn main() {}\n", vec![spec]);
    h.keys(":format<CR>");
    assert_eq!(h.text(), "// main.rs\nfn main() {}\n");
}

#[test]
fn format_on_save_external_formatter_and_bang_bypass() {
    let (mut h, path) = open_rust("fos_ext", "fn main() {}\n", vec![upper_rust()]);
    h.keys(":set autoformat<CR>");

    // `:w!` bypasses auto-format.
    h.keys("olet x = 1;<Esc>:w!<CR>");
    assert_eq!(read(&path), "fn main() {}\nlet x = 1;\n");

    // `:w` formats before writing.
    h.keys(":w<CR>");
    assert_eq!(h.text(), "FN MAIN() {}\nLET X = 1;\n");
    assert_eq!(read(&path), "FN MAIN() {}\nLET X = 1;\n");
    assert!(!h.app.editor.current().1.is_modified());
}

#[test]
fn format_on_save_per_language_override() {
    // Global auto_format is false, but spec overrides it to true.
    let spec = upper_rust().with_auto_format(true);
    let (mut h, path) = open_rust("fos_override_on", "fn main() {}\n", vec![spec]);
    assert!(!h.app.editor.config.options.auto_format);
    h.keys(":w<CR>");
    assert_eq!(read(&path), "FN MAIN() {}\n");

    // Global auto_format is true, but spec overrides it to false.
    let spec = upper_rust().with_auto_format(false);
    let (mut h, path) = open_rust("fos_override_off", "fn main() {}\n", vec![spec]);
    h.keys(":set autoformat<CR>:w<CR>");
    assert_eq!(read(&path), "fn main() {}\n");
}

#[test]
fn format_on_save_external_failure_still_writes_file() {
    let failing = FormatterSpec::new(&["rust"], &["sh", "-c", "echo 'bad input' >&2; exit 1"]);
    let (mut h, path) = open_rust("fos_ext_fail", "fn main() {}\n", vec![failing]);
    h.keys(":set autoformat<CR>");
    h.keys("olet x = 1;<Esc>:w<CR>");
    assert_eq!(
        read(&path),
        "fn main() {}\nlet x = 1;\n",
        "user edits are saved even when formatter fails"
    );
    assert!(!h.app.editor.current().1.is_modified());
    assert!(
        h.message().is_some_and(|m| m.contains("bad input")),
        "{:?}",
        h.message()
    );
}

#[test]
fn format_on_save_wq_with_external_formatter() {
    let (mut h, path) = open_rust("fos_wq_ext", "fn main() {}\n", vec![upper_rust()]);
    h.keys(":set autoformat<CR>");
    h.keys("olet a = 1;<Esc>:wq<CR>");
    assert!(h.app.editor.should_quit);
    assert_eq!(read(&path), "FN MAIN() {}\nLET A = 1;\n");
}

#[test]
fn format_on_save_with_lsp_writes_formatted_text() {
    let fake = FakeLsp::new();
    fake.on("textDocument/formatting", |_| {
        Json::Arr(vec![edit(1, 0, 1, 4, "  ")])
    });
    let initial = "fn main() {\n    let x = 1;\n}\n";
    let (mut h, path) = open_rust_lsp("fos_lsp", initial, &fake, Vec::new());
    h.keys(":set autoformat<CR>");
    h.keys(":w<CR>");
    h.wait_until(|h| h.text().contains("\n  let") && !h.app.editor.current().1.is_modified());
    assert_eq!(read(&path), "fn main() {\n  let x = 1;\n}\n");
    assert_eq!(fake.count("textDocument/formatting"), 1);
    h.wait_until(|_| fake.count("textDocument/didSave") == 1);
}

#[test]
fn format_on_save_with_lsp_bang_bypasses_format() {
    let fake = FakeLsp::new();
    fake.on("textDocument/formatting", |_| {
        Json::Arr(vec![edit(1, 0, 1, 4, "  ")])
    });
    let initial = "fn main() {\n    let x = 1;\n}\n";
    let (mut h, path) = open_rust_lsp("fos_lsp_bang", initial, &fake, Vec::new());
    h.keys(":set autoformat<CR>");
    h.keys(":w!<CR>");
    assert_eq!(read(&path), initial);
    assert_eq!(fake.count("textDocument/formatting"), 0);
}

#[test]
fn format_on_save_wq_with_lsp() {
    let fake = FakeLsp::new();
    fake.on("textDocument/formatting", |_| {
        Json::Arr(vec![edit(1, 0, 1, 4, "  ")])
    });
    let initial = "fn main() {\n    let x = 1;\n}\n";
    let (mut h, path) = open_rust_lsp("fos_wq_lsp", initial, &fake, Vec::new());
    h.keys(":set autoformat<CR>");
    h.keys(":wq<CR>");
    h.wait_until(|h| h.app.editor.should_quit);
    assert_eq!(read(&path), "fn main() {\n  let x = 1;\n}\n");
}

#[test]
fn format_on_save_lsp_timeout_writes_without_hanging() {
    let fake = FakeLsp::new();
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    fake.on("textDocument/formatting", move |_| {
        let _ = rx.recv_timeout(std::time::Duration::from_secs(5));
        Json::Arr(Vec::new())
    });
    let initial = "fn main() {\n    let x = 1;\n}\n";
    let (mut h, path) = open_rust_lsp("fos_lsp_timeout", initial, &fake, Vec::new());
    h.keys(":set autoformat<CR>");
    h.keys("Go// hi<Esc>:w<CR>");
    // Advance fake clock past the format-on-save timeout (2000 ms).
    h.tick(2500);
    assert!(!h.app.editor.current().1.is_modified());
    assert_eq!(read(&path), format!("{initial}// hi\n"));
    assert!(
        h.message().is_some_and(|m| m.contains("timed out")),
        "{:?}",
        h.message()
    );
    let _ = tx.send(());
}

#[test]
fn format_on_save_lsp_drops_stale_edits_when_text_changes() {
    let fake = FakeLsp::new();
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    fake.on("textDocument/formatting", move |_| {
        let _ = rx.recv_timeout(std::time::Duration::from_secs(5));
        Json::Arr(vec![edit(0, 0, 0, 2, "STALE")])
    });
    let initial = "fn main() {\n    let x = 1;\n}\n";
    let (mut h, path) = open_rust_lsp("fos_lsp_stale", initial, &fake, Vec::new());
    h.keys(":set autoformat<CR>:w<CR>");
    // Edit the buffer while the format reply is in flight.
    h.keys("Go// keep<Esc>");
    let _ = tx.send(());
    h.wait_until(|h| !h.app.editor.current().1.is_modified());
    assert_eq!(read(&path), format!("{initial}// keep\n"));
    assert!(
        !h.text().contains("STALE"),
        "stale format edits must be dropped"
    );
}

#[test]
fn format_on_save_ctrl_s_and_xit_and_wall() {
    // <C-s> formats with LSP when autoformat is on.
    let fake = FakeLsp::new();
    fake.on("textDocument/formatting", |_| {
        Json::Arr(vec![edit(1, 0, 1, 4, "  ")])
    });
    let initial = "fn main() {\n    let x = 1;\n}\n";
    let (mut h, path) = open_rust_lsp("fos_ctrl_s", initial, &fake, Vec::new());
    h.keys(":set autoformat<CR><C-s>");
    h.wait_until(|h| h.text().contains("\n  let") && !h.app.editor.current().1.is_modified());
    assert_eq!(read(&path), "fn main() {\n  let x = 1;\n}\n");

    // :x quits without formatting when unmodified, and formats when modified.
    let (mut h, path) = open_rust("fos_xit", "fn main() {}\n", vec![upper_rust()]);
    h.keys(":set autoformat<CR>:x<CR>");
    assert!(h.app.editor.should_quit);
    assert_eq!(
        read(&path),
        "fn main() {}\n",
        "unmodified :x does not write"
    );

    let (mut h, path) = open_rust("fos_xit_mod", "fn main() {}\n", vec![upper_rust()]);
    h.keys(":set autoformat<CR>olet y = 2;<Esc>:x<CR>");
    assert!(h.app.editor.should_quit);
    assert_eq!(read(&path), "FN MAIN() {}\nLET Y = 2;\n");

    // :wa runs external formatters on modified buffers.
    let (mut h, path) = open_rust("fos_wa", "fn main() {}\n", vec![upper_rust()]);
    h.keys(":set autoformat<CR>olet z = 3;<Esc>:wa<CR>");
    assert_eq!(read(&path), "FN MAIN() {}\nLET Z = 3;\n");
}

#[test]
fn formatter_picks_first_installed_spec_for_language() {
    let missing = FormatterSpec::new(&["rust"], &["vibi-no-such-formatter-bin"]);
    let (mut h, _) = open_rust(
        "ext_fallback",
        "fn main() {}\n",
        vec![missing, upper_rust()],
    );
    h.keys(":format<CR>");
    assert_eq!(h.text(), "FN MAIN() {}\n");
}

/// Open `src/main.rs` by its path relative to the working directory.
/// Return the absolute path too. The file is in the target directory, which
/// is below the working directory.
fn open_relative(name: &str, formatters: Vec<FormatterSpec>) -> (Harness, PathBuf) {
    let cwd = std::env::current_dir().expect("the working directory");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let path = dir.join("main.rs");
    fs::create_dir_all(&dir).expect("create the directory");
    fs::write(&path, "fn main() {}\n").expect("write main.rs");
    let mut h = Harness::new("");
    h.app.editor.config.formatters = formatters;
    let relative = path.strip_prefix(&cwd).expect("below the cwd");
    h.keys(&format!(":e {}<CR>", relative.display()));
    (h, path)
}

#[test]
fn a_write_to_the_absolute_path_of_the_buffer_checks_the_disk() {
    let (mut h, path) = open_relative("format_own_file", Vec::new());
    fs::write(&path, "from outside\n").expect("write main.rs");
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    let file = fs::File::options().write(true).open(&path).expect("open");
    file.set_modified(later).expect("set the time");

    h.keys(&format!(":w {}<CR>", path.display()));
    assert_eq!(read(&path), "from outside\n");
    assert!(
        h.message().is_some_and(|m| m.contains("has been changed")),
        "{:?}",
        h.message()
    );
}

#[test]
fn a_write_to_the_absolute_path_of_the_buffer_keeps_its_language() {
    let upper = upper_rust().with_auto_format(true);
    let (mut h, path) = open_relative("format_own_language", vec![upper]);
    h.keys(&format!(":set ft=python<CR>:w {}<CR>", path.display()));
    assert_eq!(read(&path), "fn main() {}\n");
}

#[test]
fn a_write_to_another_file_uses_the_filetype_rules() {
    let upper = upper_rust().with_auto_format(true);
    let (mut h, path) = open_rust("other_file_rule", "fn main() {}\n", vec![upper]);
    h.app.editor.config.filetypes.add(".rs.tpl", "rust");
    let other = path.with_file_name("main.rs.tpl");
    h.keys(&format!(":w {}<CR>", other.display()));
    assert_eq!(read(&other), "FN MAIN() {}\n");
}

#[test]
fn a_server_exit_drops_a_save_that_a_later_write_replaced() {
    let fake = FakeLsp::new();
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    fake.on("textDocument/formatting", move |_| {
        let _ = rx.recv_timeout(std::time::Duration::from_secs(5));
        Json::Arr(Vec::new())
    });
    let (mut h, _) = open_rust_lsp("fos_lsp_replaced", "fn main() {}\n", &fake, Vec::new());
    h.keys(":set autoformat<CR>:wq<CR>");
    h.wait_until(|_| fake.count("textDocument/formatting") == 1);
    h.keys(":w!<CR>");
    fake.crash();
    h.wait_until(|h| h.message().is_some_and(|m| m.contains("exited")));
    assert!(!h.app.editor.should_quit, "`:w!` replaced the `:wq`");
    let _ = tx.send(());
}
