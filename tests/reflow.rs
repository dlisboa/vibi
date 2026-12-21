//! Hard-wrap, `:reflow`, `gq` fallback, and insert-mode auto-wrap.

use std::fs;
use std::path::PathBuf;

use vibi::testing::harness::Harness;

/// A temporary directory for tests that open named files with a language.
fn tmp(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create test directory");
    dir
}

#[test]
fn set_textwidth_and_autowrap_options() {
    let mut h = Harness::new("|hello\n");
    assert_eq!(h.app.editor.config.options.text_width, None);
    assert!(h.app.editor.config.options.auto_wrap);

    h.keys(":set tw=72<CR>");
    assert_eq!(h.app.editor.config.options.text_width, Some(72));
    h.keys(":set tw?<CR>");
    assert_eq!(h.message().as_deref(), Some("textwidth=72"));

    h.keys(":set textwidth=0<CR>");
    assert_eq!(h.app.editor.config.options.text_width, None);
    h.keys(":set textwidth?<CR>");
    assert_eq!(h.message().as_deref(), Some("textwidth=0"));

    h.keys(":set noaw<CR>");
    assert!(!h.app.editor.config.options.auto_wrap);
    h.keys(":set autowrap!<CR>");
    assert!(h.app.editor.config.options.auto_wrap);
}

#[test]
fn reflow_command_wraps_plain_prose_and_undoes_in_one_step() {
    let input = "|one two three four five six seven\n";
    let mut h = Harness::new(input);
    h.keys(":set tw=15<CR>:reflow<CR>");
    assert_eq!(h.text(), "one two three\nfour five six\nseven\n");
    h.keys("u");
    assert_eq!(h.text(), "one two three four five six seven\n");
}

#[test]
fn reflow_command_takes_explicit_width_and_range() {
    let mut h = Harness::new("|alpha beta gamma delta\n\none two three four\n");
    h.keys(":reflow 12<CR>");
    assert_eq!(
        h.text(),
        "alpha beta\ngamma delta\n\none two three four\n",
        "without a range, :reflow wraps the current paragraph only"
    );
    h.keys(":%reflow 10<CR>");
    assert_eq!(
        h.text(),
        "alpha beta\ngamma\ndelta\n\none two\nthree four\n"
    );
}

#[test]
fn reflow_ex_alias_gq_and_invalid_width() {
    let mut h = Harness::new("|one two three four five\n");
    h.keys(":gq 10<CR>");
    assert_eq!(h.text(), "one two\nthree four\nfive\n");

    h.keys(":reflow 0<CR>");
    assert!(h.message().is_some_and(|m| m.starts_with("E474")));
    h.keys(":reflow abc<CR>");
    assert!(h.message().is_some_and(|m| m.starts_with("E474")));
}

#[test]
fn reflow_refuses_unmodifiable_buffer() {
    let mut h = Harness::new("|one two three four five\n");
    h.app.editor.current_mut().1.modifiable = false;
    h.keys(":reflow 10<CR>");
    assert_eq!(h.text(), "one two three four five\n");
    assert_eq!(h.message().as_deref(), Some("Buffer is not modifiable"));
}

#[test]
fn gq_operator_falls_back_to_reflow_without_lsp() {
    let mut h = Harness::new("|alpha beta\ngamma delta epsilon\n\nkeep me long long long\n");
    h.keys(":set tw=14<CR>gqap");
    assert_eq!(
        h.text(),
        "alpha beta\ngamma delta\nepsilon\n\nkeep me long long long\n"
    );
    h.keys("u");
    assert_eq!(
        h.text(),
        "alpha beta\ngamma delta epsilon\n\nkeep me long long long\n"
    );
}

#[test]
fn gqq_reflows_single_line_without_lsp() {
    let mut h = Harness::new("|one two three four\nfive six\n");
    h.keys(":set tw=10<CR>gqq");
    assert_eq!(h.text(), "one two\nthree four\nfive six\n");
}

#[test]
fn visual_gq_reflows_selected_lines_without_lsp() {
    let mut h = Harness::new("|one two\nthree four five\nsix seven\n");
    h.keys(":set tw=12<CR>Vjgq");
    assert_eq!(h.text(), "one two\nthree four\nfive\nsix seven\n");
    h.keys("u");
    assert_eq!(h.text(), "one two\nthree four five\nsix seven\n");
}

#[test]
fn reflow_preserves_comments_blockquotes_and_lists() {
    let mut h = Harness::new(
        "|    // first line of comment\n    // second line of comment\n    //\n    // third paragraph here\n",
    );
    h.keys(":set tw=22<CR>:%reflow<CR>");
    assert_eq!(
        h.text(),
        "    // first line of\n    // comment second\n    // line of comment\n    //\n    // third paragraph\n    // here\n"
    );

    let mut md = Harness::new(
        "|- first bullet item with many words\n  and a continuation\n- second bullet item\n",
    );
    md.keys(":set tw=20<CR>:%reflow<CR>");
    assert_eq!(
        md.text(),
        "- first bullet item\n  with many words\n  and a continuation\n- second bullet item\n"
    );

    let mut quote = Harness::new("|> quoted prose that spans\n> across two lines here\n");
    quote.keys(":set tw=18<CR>:%reflow<CR>");
    assert_eq!(
        quote.text(),
        "> quoted prose\n> that spans\n> across two lines\n> here\n"
    );
}

#[test]
fn insert_mode_auto_wrap_plain_prose_and_single_undo() {
    let mut h = Harness::new("|");
    h.keys(":set tw=15<CR>");
    h.keys("ione two three four five<Esc>");
    assert_eq!(h.text(), "one two three\nfour five");
    h.keys("u");
    assert_eq!(h.text(), "");
}

#[test]
fn insert_mode_auto_wrap_disabled_by_default_and_by_noaw() {
    let mut h = Harness::new("|");
    h.keys("ione two three four five six seven<Esc>");
    assert_eq!(h.text(), "one two three four five six seven");

    let mut h2 = Harness::new("|");
    h2.keys(":set tw=15 noaw<CR>");
    h2.keys("ione two three four five<Esc>");
    assert_eq!(h2.text(), "one two three four five");
}

#[test]
fn insert_mode_auto_wrap_continues_comments_in_rust_and_skips_code() {
    let dir = tmp("reflow_rust");
    let path = dir.join("lib.rs");
    fs::write(&path, "/// \n").expect("write");
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>:set tw=20<CR>", path.display()));
    h.keys("Ahello world from rust doc<Esc>");
    assert_eq!(h.text(), "/// hello world from\n/// rust doc\n");

    // Regular Rust code does not auto-wrap when typing past textwidth.
    // `o` continues `/// `; `<CR>` strips the empty continued prefix.
    h.keys("o<CR>let very_long_name = something_else;<Esc>");
    assert_eq!(
        h.text(),
        "/// hello world from\n/// rust doc\nlet very_long_name = something_else;\n"
    );
}

#[test]
fn insert_mode_auto_wrap_continues_python_and_lua_comments() {
    let dir = tmp("reflow_py_lua");
    let py = dir.join("app.py");
    fs::write(&py, "# \n").expect("write");
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>:set tw=18<CR>", py.display()));
    h.keys("Apython comment wraps cleanly<Esc>");
    assert_eq!(h.text(), "# python comment\n# wraps cleanly\n");

    let lua = dir.join("init.lua");
    fs::write(&lua, "-- \n").expect("write");
    h.keys(&format!(":e {}<CR>:set tw=18<CR>", lua.display()));
    h.keys("Alua comment wraps here<Esc>");
    assert_eq!(h.text(), "-- lua comment\n-- wraps here\n");
}

#[test]
fn insert_mode_auto_wrap_markdown_lists_quotes_and_headings() {
    let dir = tmp("reflow_md");
    let md = dir.join("notes.md");
    fs::write(&md, "").expect("write");
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>:set tw=18<CR>", md.display()));
    h.keys("i- first item wraps cleanly<Esc>");
    assert_eq!(h.text(), "- first item wraps\n  cleanly");

    h.keys("o<C-u>> quoted text wraps too<Esc>");
    assert_eq!(
        h.text(),
        "- first item wraps\n  cleanly\n> quoted text\n> wraps too\n"
    );

    h.keys("o<C-u># Heading stays on a single line<Esc>");
    assert_eq!(
        h.text(),
        "- first item wraps\n  cleanly\n> quoted text\n> wraps too\n# Heading stays on a single line\n"
    );
}

#[test]
fn insert_mode_auto_wrap_respects_unicode_display_width() {
    let mut h = Harness::new("|");
    h.keys(":set tw=10<CR>");
    // Each CJK char is 2 cells: "日本" (4) + " " (1) + "語文字" (6) = 11 > 10.
    h.keys("i日本 語文字<Esc>");
    assert_eq!(h.text(), "日本\n語文字");
}

#[test]
fn insert_mode_auto_wrap_spans_multiple_lines_in_list_and_comment() {
    let dir = tmp("reflow_multi_line");
    let md = dir.join("list.md");
    fs::write(&md, "").expect("write");
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>:set tw=15<CR>", md.display()));
    h.keys("i1. one two three four five six seven<Esc>");
    assert_eq!(h.text(), "1. one two\n   three four\n   five six\n   seven");
    h.keys("u");
    assert_eq!(h.text(), "");
}

#[test]
fn insert_mode_auto_wrap_with_autopairs_at_boundary() {
    let mut h = Harness::new("|");
    h.keys(":set tw=14<CR>");
    h.keys("ione two three (x<Esc>");
    assert_eq!(h.text(), "one two three\n(x)");
}

#[test]
fn dot_range_and_visual_range_reflow() {
    let mut h = Harness::new("|alpha beta gamma delta\nepsilon zeta\n");
    h.keys(":.reflow 12<CR>");
    assert_eq!(h.text(), "alpha beta\ngamma delta\nepsilon zeta\n");

    let mut h2 = Harness::new("|alpha beta\ngamma delta\nepsilon zeta\n");
    h2.keys("Vj:reflow 25<CR>");
    assert_eq!(h2.text(), "alpha beta gamma delta\nepsilon zeta\n");
}
