//! Built-in line commenting with `gcc`.

use std::path::PathBuf;

use vibi::testing::harness::Harness;

/// A harness with `markup` and `path` set as the document path.
fn with_path(markup: &str, path: &str) -> Harness {
    let mut h = Harness::new(markup);
    h.app.editor.current_mut().1.path = Some(PathBuf::from(path));
    h
}

/// A harness with `markup` and an explicit language id.
fn with_lang(markup: &str, lang: &str) -> Harness {
    let mut h = Harness::new(markup);
    h.app.editor.current_mut().1.set_language(Some(lang));
    h
}

#[test]
fn gcc_toggles_single_line_for_slash_languages() {
    for path in [
        "main.rs", "app.js", "app.ts", "app.tsx", "app.jsx", "main.go", "main.c", "main.cpp",
    ] {
        let mut h = with_path("|let x = 1;\n", path);
        h.keys("gcc");
        assert_eq!(h.text(), "// let x = 1;\n", "{path}: comment");
        h.keys("gcc");
        assert_eq!(h.text(), "let x = 1;\n", "{path}: uncomment");
    }
}

#[test]
fn gcc_toggles_single_line_for_hash_and_dash_languages() {
    for (path, prefix) in [
        ("app.py", "#"),
        ("app.rb", "#"),
        ("Gemfile", "#"),
        ("run.sh", "#"),
        ("init.fish", "#"),
        ("Cargo.toml", "#"),
        ("config.yaml", "#"),
        ("Dockerfile", "#"),
        ("init.lua", "--"),
    ] {
        let mut h = with_path("|value = 1\n", path);
        h.keys("gcc");
        assert_eq!(h.text(), format!("{prefix} value = 1\n"), "{path}: comment");
        h.keys("gcc");
        assert_eq!(h.text(), "value = 1\n", "{path}: uncomment");
    }
}

#[test]
fn gcc_toggles_wrapped_comments_for_css_html_and_markdown() {
    let mut css = with_path("|color: red;\n", "site.css");
    css.keys("gcc");
    assert_eq!(css.text(), "/* color: red; */\n");
    css.keys("gcc");
    assert_eq!(css.text(), "color: red;\n");

    for path in ["index.html", "README.md"] {
        let mut h = with_path("|<p>hello</p>\n", path);
        h.keys("gcc");
        assert_eq!(h.text(), "<!-- <p>hello</p> -->\n", "{path}: comment");
        h.keys("gcc");
        assert_eq!(h.text(), "<p>hello</p>\n", "{path}: uncomment");
    }
}

#[test]
fn gcc_preserves_indentation_on_single_and_multiple_lines() {
    let mut single = with_path("    |let x = 1;\n", "main.rs");
    single.keys("gcc");
    assert_eq!(single.text(), "    // let x = 1;\n");
    single.keys("gcc");
    assert_eq!(single.text(), "    let x = 1;\n");

    let mut tabs = with_path("\t|x = 1\n", "app.py");
    tabs.keys("gcc");
    assert_eq!(tabs.text(), "\t# x = 1\n");
    tabs.keys("gcc");
    assert_eq!(tabs.text(), "\tx = 1\n");

    let mut block = with_path("    |if ok {\n        run();\n    }\n", "main.rs");
    block.keys("3gcc");
    assert_eq!(
        block.text(),
        "    // if ok {\n    //     run();\n    // }\n"
    );
    block.keys("3gcc");
    assert_eq!(block.text(), "    if ok {\n        run();\n    }\n");
}

#[test]
fn gcc_uncomments_without_space_and_preserves_extra_spaces() {
    let mut tight = with_path("|//let x = 1;\n", "main.rs");
    tight.keys("gcc");
    assert_eq!(tight.text(), "let x = 1;\n");

    let mut extra = with_path("|//     run();\n", "main.rs");
    extra.keys("gcc");
    assert_eq!(extra.text(), "    run();\n");

    let mut html_tight = with_path("|<!--hi-->\n", "index.html");
    html_tight.keys("gcc");
    assert_eq!(html_tight.text(), "hi\n");
}

#[test]
fn gcc_with_count_handles_mixed_and_blank_lines() {
    let mut mixed = with_path("|// a\nb\n// c\n", "main.rs");
    mixed.keys("3gcc");
    assert_eq!(mixed.text(), "// // a\n// b\n// // c\n");
    mixed.keys("3gcc");
    assert_eq!(mixed.text(), "// a\nb\n// c\n");

    let mut with_blank = with_path("|let a = 1;\n\nlet b = 2;\n", "main.rs");
    with_blank.keys("3gcc");
    assert_eq!(with_blank.text(), "// let a = 1;\n\n// let b = 2;\n");
    with_blank.keys("3gcc");
    assert_eq!(with_blank.text(), "let a = 1;\n\nlet b = 2;\n");

    let mut clamped = with_path("|a\nb\n", "main.rs");
    clamped.keys("99gcc");
    assert_eq!(clamped.text(), "// a\n// b\n");
}

#[test]
fn gcc_on_blank_line_is_a_no_op() {
    let mut h = with_path("|   \n", "main.rs");
    let before_rev = h.app.editor.current().1.history.revision();
    h.keys("gcc");
    assert_eq!(h.text(), "   \n");
    assert_eq!(h.app.editor.current().1.history.revision(), before_rev);
}

#[test]
fn gcc_is_one_undo_step_and_dot_repeatable() {
    let mut h = with_path("|a\nb\nc\nd\n", "main.rs");
    h.keys("2gcc");
    assert_eq!(h.text(), "// a\n// b\nc\nd\n");
    h.keys("u");
    assert_eq!(h.text(), "a\nb\nc\nd\n");
    h.keys("<C-r>");
    assert_eq!(h.text(), "// a\n// b\nc\nd\n");

    let mut dot = with_path("|a\nb\nc\nd\n", "main.rs");
    dot.keys("gccj.");
    assert_eq!(dot.text(), "// a\n// b\nc\nd\n");
    dot.keys("j2.");
    assert_eq!(dot.text(), "// a\n// b\n// c\n// d\n");
}

#[test]
fn gcc_handles_unsupported_language_and_shebang_and_set_language() {
    let mut plain = Harness::new("|hello\n");
    plain.keys("gcc");
    assert_eq!(plain.text(), "hello\n");
    assert_eq!(
        plain.message().as_deref(),
        Some("No comment syntax for this buffer")
    );
    assert!(plain.app.editor.failed);

    let mut json = with_path("|{\"a\": 1}\n", "data.json");
    json.keys("gcc");
    assert_eq!(json.text(), "{\"a\": 1}\n");
    assert_eq!(
        json.message().as_deref(),
        Some("No comment syntax for this buffer")
    );

    let mut shebang = Harness::new("#!/usr/bin/env python3\n|print(1)\n");
    shebang.keys("gcc");
    assert_eq!(shebang.text(), "#!/usr/bin/env python3\n# print(1)\n");

    let mut explicit = with_lang("|let x = 1;\n", "rust");
    explicit.keys("gcc");
    assert_eq!(explicit.text(), "// let x = 1;\n");
}

#[test]
fn gcc_handles_unicode_no_trailing_newline_and_multicursor() {
    let mut unicode = with_path("  |let s = \"日本語\";\n", "main.rs");
    unicode.keys("gcc");
    assert_eq!(unicode.text(), "  // let s = \"日本語\";\n");
    unicode.keys("gcc");
    assert_eq!(unicode.text(), "  let s = \"日本語\";\n");

    let mut no_nl = with_path("|let x = 1;", "main.rs");
    no_nl.keys("gcc");
    assert_eq!(no_nl.text(), "// let x = 1;");
    no_nl.keys("gcc");
    assert_eq!(no_nl.text(), "let x = 1;");

    let mut multi = with_path("|a\nb\n|c\n", "main.rs");
    multi.keys("gcc");
    assert_eq!(multi.text(), "// a\nb\n// c\n");
    multi.keys("u");
    assert_eq!(multi.text(), "a\nb\nc\n");
}

#[test]
fn gc_is_not_an_operator_and_shows_in_which_key() {
    let mut h = with_path("|let x = 1;\nlet y = 2;\n", "main.rs");
    h.keys("gcj");
    assert_eq!(h.text(), "let x = 1;\nlet y = 2;\n");

    h.keys("g");
    h.tick(300);
    assert!(h.screen().contains("+comment"), "{}", h.screen());
    h.keys("c");
    h.tick(300);
    assert!(h.screen().contains("Toggle line comment"), "{}", h.screen());
    h.keys("c");
    assert_eq!(h.text(), "// let x = 1;\nlet y = 2;\n");
}
