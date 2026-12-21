//! Syntax-aware `<C-9>`, text objects and function motions.
#![cfg(feature = "static-grammars")]

use std::path::PathBuf;

use vibi::testing::harness::Harness;

const SRC: &str =
    "fn add(a: i32, b: i32) -> i32 {\n    let s = a + b * 2;\n    s\n}\n\nfn two() {}\n";

/// A harness with `SRC` in a `.rs` file, so that it gets the Rust grammar.
fn rust(name: &str, keys: &str) -> Harness {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("lib.rs");
    std::fs::write(&path, SRC).expect("write");
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>", path.display()));
    assert!(h.app.editor.current().1.syntax.is_some());
    h.keys(keys);
    h
}

fn selection(h: &Harness) -> String {
    let (view, doc) = h.app.editor.current();
    let (s, e) = view.cursors.primary().range();
    doc.text.slice(s..e).to_string()
}

#[test]
fn alt_o_rust_expr_to_stmt_to_block_to_fn() {
    let mut h = rust("synobj_widen", "2Gfb");
    h.keys("<C-9>");
    assert_eq!(selection(&h), "b");
    h.keys("<C-9>");
    assert_eq!(selection(&h), "b * 2");
    h.keys("<C-9>");
    assert_eq!(selection(&h), "a + b * 2");
    h.keys("<C-9>");
    assert_eq!(selection(&h), "let s = a + b * 2;");
    h.keys("<C-9>");
    assert!(
        selection(&h).starts_with("{\n    let s"),
        "{}",
        selection(&h)
    );
    h.keys("<C-9>");
    assert!(selection(&h).starts_with("fn add"), "{}", selection(&h));
    h.keys("<C-0>");
    assert!(selection(&h).starts_with("{\n"));
}

#[test]
fn daf_deletes_function() {
    let h = rust("synobj_daf", "2Gdaf");
    assert_eq!(h.text(), "\n\nfn two() {}\n");
}

#[test]
fn dif_deletes_the_body() {
    let h = rust("synobj_dif", "2Gdif");
    assert!(
        h.text().starts_with("fn add(a: i32, b: i32) -> i32 {}"),
        "{}",
        h.text()
    );
}

#[test]
fn cia_changes_argument() {
    let h = rust("synobj_cia", "fbcia<Esc>");
    assert!(
        h.text().starts_with("fn add(a: i32, ) -> i32"),
        "{}",
        h.text()
    );
    let h = rust("synobj_daa", "fbdaa");
    assert!(
        h.text().starts_with("fn add(a: i32) -> i32"),
        "{}",
        h.text()
    );
}

#[test]
fn next_function_motion() {
    let mut h = rust("synobj_motion", "]f");
    assert_eq!(
        h.app.editor.current().0.cursors.primary().pos,
        SRC.find("fn two").expect("two")
    );
    h.keys("[f");
    assert_eq!(h.app.editor.current().0.cursors.primary().pos, 0);
}

#[test]
fn text_objects_without_syntax_fail_quietly() {
    let mut h = Harness::new("|plain text");
    h.keys("daf");
    assert_eq!(h.text(), "plain text");
}

#[test]
fn object_queries_compile() {
    for id in [
        "rust",
        "python",
        "javascript",
        "typescript",
        "typescriptreact",
        "go",
        "c",
    ] {
        let config = vibi::syntax::languages::for_id(id).expect("a grammar");
        assert!(
            config.objects().is_some(),
            "the text object query of {id} compiles"
        );
    }
}
