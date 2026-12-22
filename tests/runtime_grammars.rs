//! Runtime tree-sitter grammar loading: pack compilation, `dlopen` / `dlsym`,
//! ABI checks, custom packs, `:grammar` commands and `vibi --health`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use ropey::Rope;
use vibi::core::changeset::{ChangeSet, Edit};
use vibi::syntax::builder::{self, SourceMode};
use vibi::syntax::languages::{self, LanguageConfig};
use vibi::syntax::loader::{self, LoadError};
use vibi::syntax::{Syntax, registry};

fn test_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp/runtime_grammars")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create test dir");
    dir
}

fn scope_at(syntax: &Syntax, text: &Rope, pos: usize) -> Option<String> {
    let line = text.char_to_line(pos);
    syntax
        .highlights(text, line..line + 1)
        .iter()
        .rev()
        .find(|h| h.start <= pos && pos < h.end)
        .map(|h| syntax.scope(h.capture).to_string())
}

fn build_rust_pack(dir: &Path) {
    let spec = registry::find("rust").expect("rust in catalog");
    let report = builder::build_pack(spec, dir, SourceMode::CargoCache)
        .expect("build rust pack from cargo cache");
    assert_eq!(report.name, "rust");
    assert!(report.bytes > 0);
    assert!(dir.join("rust/parser.dylib").is_file());
    assert!(dir.join("rust/highlights.scm").is_file());
}

#[test]
fn load_rust_pack_highlights_edits_and_text_objects() {
    let dir = test_dir("rust_pack");
    build_rust_pack(&dir);
    let config: &'static LanguageConfig = Box::leak(Box::new(
        languages::load_from_dir(&dir, "rust").expect("load rust pack from disk"),
    ));
    let mut text = Rope::from_str("fn main() {\n    let x = \"hi\"; // note\n}\n");
    let mut syntax = Syntax::parse_with_config(&text, config, "rust").expect("parse");
    assert!(scope_at(&syntax, &text, 0).is_some_and(|s| s.starts_with("keyword")));
    assert!(scope_at(&syntax, &text, 3).is_some_and(|s| s.starts_with("function")));
    assert!(scope_at(&syntax, &text, 25).is_some_and(|s| s.starts_with("string")));
    assert!(scope_at(&syntax, &text, 32).is_some_and(|s| s.starts_with("comment")));
    assert!(
        config.objects().is_some(),
        "built-in textobject query compiles"
    );

    // Incremental edit matches a fresh parse.
    let old = text.clone();
    let cs = ChangeSet::from_edits(
        old.len_chars(),
        [Edit {
            start: 0,
            end: 0,
            text: Some("pub ".to_string()),
        }],
    );
    cs.apply(&mut text);
    syntax.update(&cs, &old, &text);
    let fresh = Syntax::parse_with_config(&text, config, "rust").expect("fresh parse");
    assert_eq!(syntax.sexp(), fresh.sexp());
}

#[test]
fn load_markdown_pack_with_inline_layer() {
    let spec = registry::find("markdown").expect("markdown in catalog");
    if builder::find_in_cargo_cache(spec).is_none() {
        return;
    }
    let dir = test_dir("markdown_pack");
    builder::build_pack(spec, &dir, SourceMode::CargoCache).expect("build markdown pack");
    assert!(dir.join("markdown/inline.dylib").is_file());
    assert!(dir.join("markdown/inline.scm").is_file());

    let config: &'static LanguageConfig = Box::leak(Box::new(
        languages::load_from_dir(&dir, "markdown").expect("load markdown pack"),
    ));
    let src = "# Title\n\nsome `code` and **bold**.\n";
    let text = Rope::from_str(src);
    let syntax = Syntax::parse_with_config(&text, config, "markdown").expect("parse");
    let at = |needle: &str| {
        let byte = src.find(needle).expect("needle");
        scope_at(&syntax, &text, src[..byte].chars().count())
    };
    assert_eq!(at("Title").as_deref(), Some("markup.heading"));
    assert_eq!(at("code").as_deref(), Some("markup.raw"));
    assert_eq!(at("bold").as_deref(), Some("markup.bold"));
}

#[test]
fn custom_user_pack_loads_outside_catalog() {
    let dir = test_dir("custom_pack");
    build_rust_pack(&dir);
    // Reuse the compiled rust grammar under a custom language id that is
    // not in GRAMMARS, with a custom symbol wrapper.
    let c_file = dir.join("custom.c");
    fs::write(
        &c_file,
        "extern const void *tree_sitter_rust(void);\nconst void *tree_sitter_mycustom(void) { return tree_sitter_rust(); }\n",
    )
    .expect("write wrapper");
    let custom_dir = dir.join("mycustom");
    fs::create_dir_all(&custom_dir).expect("mkdir");
    let status = Command::new("cc")
        .args(["-O2", "-shared", "-fPIC"])
        .arg(&c_file)
        .arg(dir.join("rust/parser.dylib"))
        .arg("-o")
        .arg(custom_dir.join("parser.dylib"))
        .status()
        .expect("cc wrapper");
    assert!(status.success());
    fs::copy(
        dir.join("rust/highlights.scm"),
        custom_dir.join("highlights.scm"),
    )
    .expect("copy highlights");
    fs::write(
        custom_dir.join("textobjects.scm"),
        "(function_item) @function.outer\n",
    )
    .expect("write textobjects");

    let config: &'static LanguageConfig = Box::leak(Box::new(
        languages::load_from_dir(&dir, "mycustom").expect("load custom pack"),
    ));
    let text = Rope::from_str("fn hi() {}\n");
    let syntax = Syntax::parse_with_config(&text, config, "mycustom").expect("parse");
    assert!(scope_at(&syntax, &text, 0).is_some_and(|s| s.starts_with("keyword")));
    assert!(config.objects().is_some());
}

#[test]
fn abi_mismatch_and_missing_symbol_give_clear_errors() {
    let dir = test_dir("error_cases");
    // 1. Wrong ABI version (first uint32_t of TSLanguage is abi_version).
    let bad_abi_c = dir.join("bad_abi.c");
    fs::write(
        &bad_abi_c,
        "#include <stdint.h>\nstatic const uint32_t fake_lang[64] = { 999 };\nconst void *tree_sitter_badabi(void) { return fake_lang; }\n",
    )
    .expect("write bad_abi.c");
    let bad_abi_lib = dir.join("bad_abi.dylib");
    let status = Command::new("cc")
        .args(["-O2", "-shared", "-fPIC"])
        .arg(&bad_abi_c)
        .arg("-o")
        .arg(&bad_abi_lib)
        .status()
        .expect("cc");
    assert!(status.success());

    let err = loader::load_library("badabi", &bad_abi_lib, "tree_sitter_badabi").unwrap_err();
    assert!(
        matches!(err, LoadError::AbiMismatch { found: 999, .. }),
        "{err}"
    );
    assert!(err.to_string().contains("999"), "{err}");

    // 2. Missing symbol on a valid dylib.
    let err = loader::load_library("badabi", &bad_abi_lib, "tree_sitter_missing").unwrap_err();
    assert!(matches!(err, LoadError::MissingSymbol { .. }), "{err}");

    // 3. Missing highlights.scm inside an existing pack.
    let no_query_dir = dir.join("noquery");
    fs::create_dir_all(&no_query_dir).expect("mkdir");
    build_rust_pack(&dir);
    fs::copy(
        dir.join("rust/parser.dylib"),
        no_query_dir.join("parser.dylib"),
    )
    .expect("copy dylib");
    let err = loader::load_pack(&dir, "noquery", "tree_sitter_rust", None).unwrap_err();
    assert!(matches!(err, LoadError::MissingQuery { .. }), "{err}");
}

#[test]
fn binary_health_and_headless_runtime_grammar_flow() {
    let bin = env!("CARGO_BIN_EXE_vibi");
    let dir = test_dir("cli_flow");
    let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.rs");
    let startup_log = dir.join("startup.log");

    // Empty grammars dir: --health lists grammars.
    let out = Command::new(bin)
        .arg("--health")
        .env("VIBI_GRAMMARS_DIR", &dir)
        .output()
        .expect("run --health");
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Tree-sitter grammars"), "{stdout}");
    assert!(stdout.contains("rust"), "{stdout}");

    // Without static-grammars, opening sample.rs shows the install hint.
    if !cfg!(feature = "lang-rust") {
        let out = Command::new(bin)
            .args(["--headless", "--print-screen", "--keys", ""])
            .arg(&sample)
            .env("VIBI_GRAMMARS_DIR", &dir)
            .output()
            .expect("run headless missing grammar");
        assert!(out.status.success());
        let screen = String::from_utf8_lossy(&out.stdout);
        assert!(
            screen.contains(":grammar install rust"),
            "missing grammar hint:\n{screen}"
        );
    }

    // Install rust pack via `:grammar install rust` in headless mode.
    let out = Command::new(bin)
        .args([
            "--headless",
            "--print-screen",
            "--keys",
            ":grammar install rust<CR>",
        ])
        .arg(&sample)
        .env("VIBI_GRAMMARS_DIR", &dir)
        .output()
        .expect("run :grammar install rust");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(dir.join("rust/parser.dylib").is_file());
    assert!(dir.join("rust/highlights.scm").is_file());

    // Now opening sample.rs with --startuptime loads and parses rust.
    let out = Command::new(bin)
        .args(["--startuptime"])
        .arg(&startup_log)
        .args(["--headless", "--keys", ":q<CR>"])
        .arg(&sample)
        .env("VIBI_GRAMMARS_DIR", &dir)
        .output()
        .expect("run with installed rust pack");
    assert!(out.status.success());
    let log = fs::read_to_string(&startup_log).expect("read startup log");
    assert!(log.contains("syntax: rust grammar loaded"), "{log}");
    assert!(log.contains("syntax: rust query compiled"), "{log}");
    assert!(log.contains("syntax: rust text parsed"), "{log}");

    // Remove pack with `:grammar remove rust`.
    let out = Command::new(bin)
        .args(["--headless", "--keys", ":grammar remove rust<CR>"])
        .env("VIBI_GRAMMARS_DIR", &dir)
        .output()
        .expect("run :grammar remove rust");
    assert!(out.status.success());
    assert!(!dir.join("rust").exists());
    let _ = Duration::from_millis(1);
}
