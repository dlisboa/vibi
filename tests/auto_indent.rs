//! Indentation detection, per-language defaults, block auto-indent, `=`
//! reindent and comment continuation across `<CR>`, `o`, `O` and undo.

use std::fs;
use std::path::PathBuf;

use vibi::testing::harness::Harness;

/// Write `content` to a unique temp file named `file` and open it in a
/// fresh harness.
fn open_file(tag: &str, file: &str, content: &str) -> (Harness, PathBuf) {
    let base = fs::canonicalize(std::env::temp_dir()).expect("temp dir");
    let dir = base.join(format!("vibi-auto-indent-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join(file);
    fs::write(&path, content).expect("write fixture");
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>", path.display()));
    (h, dir)
}

/// Harness with `markup` and `language` set on its document.
fn with_lang(markup: &str, language: &'static str) -> Harness {
    let mut h = Harness::new(markup);
    h.app.editor.current_mut().1.set_language(Some(language));
    h
}

#[test]
fn global_default_is_noexpandtab_width_4_and_ruby_json_are_2_spaces() {
    // Global default: tabs, width 4
    let mut h = Harness::new("|");
    assert!(!h.app.editor.config.options.expand_tab);
    assert_eq!(h.app.editor.config.options.tab_width, 4);
    h.keys(":set et?<CR>");
    assert_eq!(h.message().as_deref(), Some("noexpandtab"));
    h.keys(":set ts?<CR>");
    assert_eq!(h.message().as_deref(), Some("tabstop=4"));

    // Rust uses default tabs (width 4)
    let mut h = with_lang("fn main() {|", "rust");
    h.keys("olet x = 1;<Esc>");
    assert_eq!(h.text(), "fn main() {\n\tlet x = 1;");

    // Ruby defaults to expandtab + tabstop 2
    let mut h = with_lang("def greet|", "ruby");
    h.keys(":set et?<CR>");
    assert_eq!(h.message().as_deref(), Some("expandtab"));
    h.keys(":set ts?<CR>");
    assert_eq!(h.message().as_deref(), Some("tabstop=2"));
    h.keys("oputs 'hi'<Esc>");
    assert_eq!(h.text(), "def greet\n  puts 'hi'");

    // JSON defaults to expandtab + tabstop 2
    let mut h = with_lang("{|", "json");
    h.keys(":set et?<CR>");
    assert_eq!(h.message().as_deref(), Some("expandtab"));
    h.keys(":set ts?<CR>");
    assert_eq!(h.message().as_deref(), Some("tabstop=2"));
    h.keys("o\"a\": 1<Esc>");
    assert_eq!(h.text(), "{\n  \"a\": 1");

    // `:set` overrides a per-language default for the current buffer
    let mut h = with_lang("def greet|", "ruby");
    h.keys(":set noet ts=4<CR>");
    h.keys("oputs 'hi'<Esc>");
    assert_eq!(h.text(), "def greet\n\tputs 'hi'");
}

#[test]
fn detects_two_space_indent_on_open_without_changing_global_default() {
    let content = "function demo() {\n  if (x) {\n    return 1;\n  }\n}\n";
    let (mut h, dir) = open_file("two_spaces", "app.js", content);
    assert_eq!(h.app.editor.config.options.tab_width, 4);
    assert!(!h.app.editor.config.options.expand_tab);
    h.keys(":set ts?<CR>");
    assert_eq!(h.message().as_deref(), Some("tabstop=2"));
    h.keys(":set et?<CR>");
    assert_eq!(h.message().as_deref(), Some("expandtab"));
    h.keys("jo<Tab>let y = 2;<Esc>");
    assert_eq!(
        h.text(),
        "function demo() {\n  if (x) {\n      let y = 2;\n    return 1;\n  }\n}\n"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn detects_tabs_on_open_and_tab_key_inserts_tab() {
    let content = "func main() {\n\tif x {\n\t\tprintln(\"hi\")\n\t}\n}\n";
    let (mut h, dir) = open_file("tabs_go", "main.go", content);
    assert!(!h.app.editor.config.options.expand_tab);
    h.keys(":set et?<CR>");
    assert_eq!(h.message().as_deref(), Some("noexpandtab"));
    h.keys("joa := 1<Esc>");
    assert_eq!(
        h.text(),
        "func main() {\n\tif x {\n\t\ta := 1\n\t\tprintln(\"hi\")\n\t}\n}\n"
    );
    h.keys("u");
    assert_eq!(h.text(), content);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn set_tabstop_overrides_detected_indent() {
    let content = "fn f() {\n  let x = 1;\n}\n";
    let (mut h, dir) = open_file("set_override", "main.rs", content);
    h.keys(":set ts=4<CR>");
    h.keys("olet y = 2;<Esc>");
    assert_eq!(h.text(), "fn f() {\n    let y = 2;\n  let x = 1;\n}\n");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn auto_indent_after_braces_parens_brackets_and_colon() {
    let mut h = with_lang("fn main() {|", "rust");
    h.keys("olet x = 1;<Esc>");
    assert_eq!(h.text(), "fn main() {\n\tlet x = 1;");

    let mut h = with_lang("let v = vec![|", "rust");
    h.keys("a<CR>1,<Esc>");
    assert_eq!(h.text(), "let v = vec![\n\t1,");

    let mut h = with_lang("foo(|", "rust");
    h.keys("a<CR>bar,<Esc>");
    assert_eq!(h.text(), "foo(\n\tbar,");

    // Trailing comment after `{` still opens a block
    let mut h = with_lang("if x { // check|", "rust");
    h.keys("orun();<Esc>");
    assert_eq!(h.text(), "if x { // check\n\trun();");

    // Python `:` opens a block
    let mut h = with_lang("def greet(name):|", "python");
    h.keys("oprint(name)<Esc>");
    assert_eq!(h.text(), "def greet(name):\n\tprint(name)");

    let mut h = with_lang("def greet(name):|", "python");
    h.keys("a<CR>return name<Esc>");
    assert_eq!(h.text(), "def greet(name):\n\treturn name");
}

#[test]
fn enter_between_matching_brackets_expands_block() {
    let mut h = with_lang("\tfn f() {|}", "rust");
    h.keys("i<CR>let x = 1;<Esc>");
    assert_eq!(h.text(), "\tfn f() {\n\t\tlet x = 1;\n\t}");
    h.keys("u");
    assert_eq!(h.text(), "\tfn f() {}");

    // JSON expands with 2 spaces
    let mut h = with_lang("{|}", "json");
    h.keys("i<CR>\"k\": 1<Esc>");
    assert_eq!(h.text(), "{\n  \"k\": 1\n}");
}

#[test]
fn closing_brace_on_blank_line_aligns_with_opener() {
    let mut h = with_lang("  fn f() {\n      let x = 1;|", "rust");
    h.app.editor.config.options.autopairs = false;
    h.keys("a<CR>}<Esc>");
    assert_eq!(h.text(), "  fn f() {\n      let x = 1;\n  }");
}

#[test]
fn capital_o_inside_empty_block_indents() {
    let mut h = with_lang("fn main() {\n|}", "rust");
    h.keys("Olet x = 1;<Esc>");
    assert_eq!(h.text(), "fn main() {\n\tlet x = 1;\n}");
}

#[test]
fn reindent_operator_without_lsp_indents_blocks() {
    let raw = "|fn main() {\nlet x = 1;\nif x > 0 {\nprintln!(\"hi\");\n} else {\nprintln!(\"lo\");\n}\n}\n";
    let expected = "fn main() {\n\tlet x = 1;\n\tif x > 0 {\n\t\tprintln!(\"hi\");\n\t} else {\n\t\tprintln!(\"lo\");\n\t}\n}\n";
    let mut h = with_lang(raw, "rust");
    h.keys("=G");
    assert_eq!(h.text(), expected);
    h.keys("u");
    assert_eq!(h.text(), raw.replace('|', ""));
}

#[test]
fn reindent_ruby_blocks() {
    // Ruby uses 2-space indent by default
    let rb_raw = "|def f(x)\nif x\n1\nelse\n2\nend\nend\n";
    let rb_expected = "def f(x)\n  if x\n    1\n  else\n    2\n  end\nend\n";
    let mut h = with_lang(rb_raw, "ruby");
    h.keys("=G");
    assert_eq!(h.text(), rb_expected);
}

#[test]
fn comment_continuation_rust_line_and_doc_comments() {
    // `//` on `<CR>`, `o`, `O`, and splitting mid-comment
    let mut h = with_lang("    // hello|", "rust");
    h.keys("a<CR>world<Esc>");
    assert_eq!(h.text(), "    // hello\n    // world");
    h.keys("u");
    assert_eq!(h.text(), "    // hello");

    let mut h = with_lang("    // hel|lo", "rust");
    h.keys("i<CR><Esc>");
    assert_eq!(h.text(), "    // hel\n    // lo");

    let mut h = with_lang("    // hello|", "rust");
    h.keys("oworld<Esc>");
    assert_eq!(h.text(), "    // hello\n    // world");
    h.keys("u");
    assert_eq!(h.text(), "    // hello");

    let mut h = with_lang("    // hello|", "rust");
    h.keys("Oabove<Esc>");
    assert_eq!(h.text(), "    // above\n    // hello");
    h.keys("u");
    assert_eq!(h.text(), "    // hello");

    // `///` and `//!`
    let mut h = with_lang("  /// doc line|", "rust");
    h.keys("a<CR>more<Esc>");
    assert_eq!(h.text(), "  /// doc line\n  /// more");

    let mut h = with_lang("//! module doc|", "rust");
    h.keys("osecond<Esc>");
    assert_eq!(h.text(), "//! module doc\n//! second");

    let mut h = with_lang("//! module doc|", "rust");
    h.keys("Ofirst<Esc>");
    assert_eq!(h.text(), "//! first\n//! module doc");
}

#[test]
fn comment_continuation_hash_and_double_dash() {
    // Python `#` across `<CR>`, `o`, `O`
    let mut h = with_lang("    # note|", "python");
    h.keys("a<CR>next<Esc>");
    assert_eq!(h.text(), "    # note\n    # next");

    let mut h = with_lang("    # note|", "python");
    h.keys("onext<Esc>");
    assert_eq!(h.text(), "    # note\n    # next");

    let mut h = with_lang("    # note|", "python");
    h.keys("Oprev<Esc>");
    assert_eq!(h.text(), "    # prev\n    # note");

    // Lua `--` across `<CR>`, `o`, `O`
    let mut h = with_lang("  -- note|", "lua");
    h.keys("a<CR>next<Esc>");
    assert_eq!(h.text(), "  -- note\n  -- next");

    let mut h = with_lang("  -- note|", "lua");
    h.keys("onext<Esc>");
    assert_eq!(h.text(), "  -- note\n  -- next");

    let mut h = with_lang("  -- note|", "lua");
    h.keys("Oprev<Esc>");
    assert_eq!(h.text(), "  -- prev\n  -- note");
}

#[test]
fn comment_continuation_block_comments() {
    // Opening `/*` with `<CR>` and `o`
    let mut h = with_lang("    /* start|", "c");
    h.keys("a<CR>line two<Esc>");
    assert_eq!(h.text(), "    /* start\n     * line two");

    let mut h = with_lang("    /* start|", "c");
    h.keys("oline two<Esc>");
    assert_eq!(h.text(), "    /* start\n     * line two");

    // Splitting `/*|*/` expands into three lines
    let mut h = with_lang("  /*|*/", "c");
    h.keys("i<CR>body<Esc>");
    assert_eq!(h.text(), "  /*\n   * body\n   */");

    // Middle `* ` line with `<CR>`, `o`, `O`
    let mut h = with_lang("    /*\n     * first|\n     */", "c");
    h.keys("a<CR>second<Esc>");
    assert_eq!(h.text(), "    /*\n     * first\n     * second\n     */");

    let mut h = with_lang("    /*\n     * first|\n     */", "c");
    h.keys("osecond<Esc>");
    assert_eq!(h.text(), "    /*\n     * first\n     * second\n     */");

    let mut h = with_lang("    /*\n     * first|\n     */", "c");
    h.keys("Ozero<Esc>");
    assert_eq!(h.text(), "    /*\n     * zero\n     * first\n     */");

    // `O` on ` */` stays inside block comment; `o` on ` */` exits and restores base indent
    let mut h = with_lang("    /*\n     * first\n     */|", "c");
    h.keys("Osecond<Esc>");
    assert_eq!(h.text(), "    /*\n     * first\n     * second\n     */");

    let mut h = with_lang("    /*\n     * first\n     */|", "c");
    h.keys("oint x = 1;<Esc>");
    assert_eq!(h.text(), "    /*\n     * first\n     */\n    int x = 1;");

    // `O` on `/*` is outside the block comment
    let mut h = with_lang("    /*| start\n     */", "c");
    h.keys("Oint x = 0;<Esc>");
    assert_eq!(h.text(), "    int x = 0;\n    /* start\n     */");

    // Closed one-line `/* ... */` does not continue `* `
    let mut h = with_lang("    /* done */|", "c");
    h.keys("oint x = 1;<Esc>");
    assert_eq!(h.text(), "    /* done */\n    int x = 1;");
}

#[test]
fn second_enter_strips_empty_continued_comment() {
    let mut h = with_lang("    // hello|", "rust");
    h.keys("a<CR><CR>let x = 1;<Esc>");
    assert_eq!(h.text(), "    // hello\n    let x = 1;");
    h.keys("u");
    assert_eq!(h.text(), "    // hello");

    let mut h = with_lang("  /// doc|", "rust");
    h.keys("a<CR><CR>fn f() {}<Esc>");
    assert_eq!(h.text(), "  /// doc\n  fn f() {}");

    let mut h = with_lang("    /*\n     * line|", "c");
    h.keys("a<CR><CR>*/<Esc>");
    assert_eq!(h.text(), "    /*\n     * line\n    */");
}

#[test]
fn comments_do_not_continue_for_trailing_comments_or_wrong_language() {
    // Trailing comment after code
    let mut h = with_lang("    let x = 1; // note|", "rust");
    h.keys("olet y = 2;<Esc>");
    assert_eq!(h.text(), "    let x = 1; // note\n    let y = 2;");

    // `#` in Rust is an attribute, not a comment
    let mut h = with_lang("#[derive(Debug)]|", "rust");
    h.keys("ostruct S;<Esc>");
    assert_eq!(h.text(), "#[derive(Debug)]\nstruct S;\n");

    // `#` in Markdown is a heading, not a comment
    let mut h = with_lang("# Title|", "markdown");
    h.keys("obody<Esc>");
    assert_eq!(h.text(), "# Title\nbody\n");

    // `*ptr` outside a block comment is not a block comment
    let mut h = with_lang("    *ptr = 1;|", "c");
    h.keys("o*ptr = 2;<Esc>");
    assert_eq!(h.text(), "    *ptr = 1;\n    *ptr = 2;");

    // Comment-like text inside a Rust raw string does not continue
    let mut h = with_lang("let s = r#\"\n// not a comment|\n\"#;", "rust");
    h.keys("a<CR>line<Esc>");
    assert_eq!(h.text(), "let s = r#\"\n// not a comment\nline\n\"#;");
}

#[test]
fn multicursor_enter_continues_each_comment() {
    let mut h = with_lang("// one|\n// two|", "rust");
    h.keys("a<CR>more<Esc>");
    assert_eq!(h.text(), "// one\n// more\n// two\n// more");
}

#[test]
fn a_multibyte_char_at_the_line_end_does_not_panic() {
    let mut h = with_lang("see the next part →|", "markdown");
    h.keys("onext<Esc>");
    assert_eq!(h.text().trim_end(), "see the next part →\nnext");
    h.keys("a<CR>“<CR>x<Esc>");
    assert_eq!(h.text().trim_end(), "see the next part →\nnext\n“\nx");
}

#[test]
fn reindent_leaves_indentation_sensitive_languages_unchanged() {
    for language in ["python", "yaml", "markdown"] {
        let raw = "a:\n    b:\n        c\n    d\n";
        let mut h = with_lang(&format!("|{raw}"), language);
        h.keys("=G");
        assert_eq!(h.text(), raw, "{language}");
        let want = format!("`=` cannot indent {language} without a language server");
        assert_eq!(h.message(), Some(want));
    }
}
