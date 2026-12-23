//! Editing in an embedded language: comments, indent, newlines and syntax
//! objects use the language at the cursor, not that of the file.

use vibi::testing::harness::Harness;

const PAGE: &str = "<style>
.a {
  color: navy;
}
</style>
<div>
<script>
  function f(a) {
    return a * 2;
  }
</script>
</div>
";

/// A harness with `markup` as a file of `lang`.
fn with_lang(markup: &str, lang: &'static str) -> Harness {
    let mut h = Harness::new(markup);
    h.app.editor.current_mut().1.set_language(Some(lang));
    h
}

/// A harness with `PAGE` as an HTML file, after `keys`.
fn page(keys: &str) -> Harness {
    let mut h = with_lang(&format!("|{PAGE}"), "html");
    h.keys(keys);
    h
}

/// Line `n` (1-based) of the buffer.
fn line(h: &Harness, n: usize) -> String {
    h.text().lines().nth(n - 1).unwrap_or_default().to_string()
}

fn selection(h: &Harness) -> String {
    let (view, doc) = h.app.editor.current();
    let (s, e) = view.cursors.primary().range();
    doc.text.slice(s..e).to_string()
}

#[test]
fn gcc_uses_the_comment_of_the_language_at_the_line() {
    let h = page("3Ggcc");
    assert_eq!(line(&h, 3), "  /* color: navy; */");
    let h = page("9Ggcc");
    assert_eq!(line(&h, 9), "    // return a * 2;");
    let h = page("6Ggcc");
    assert_eq!(line(&h, 6), "<!-- <div> -->");
}

#[test]
fn gcc_twice_in_a_script_restores_the_line() {
    let h = page("9Ggccgcc");
    assert_eq!(h.text(), PAGE);
}

/// A selection over a tag and its body is one block: the comment of its
/// first line, so that the result is still valid HTML.
#[test]
fn visual_gc_over_two_languages_uses_the_first_line() {
    let h = page("7GVjgc");
    assert_eq!(line(&h, 7), "<!-- <script> -->");
    assert_eq!(line(&h, 8), "<!--   function f(a) { -->");
}

/// Lines that are apart take each the comment of their own language.
#[test]
fn gcc_at_two_cursors_takes_each_language() {
    let src = PAGE
        .replace("color: navy", "|color: navy")
        .replace("return", "|return");
    let mut h = with_lang(&src, "html");
    h.keys("gcc");
    assert_eq!(line(&h, 3), "  /* color: navy; */");
    assert_eq!(line(&h, 9), "    // return a * 2;");
}

#[test]
fn open_below_continues_a_script_comment() {
    let mut h = with_lang("<script>\n  // |one\n</script>\n", "html");
    h.keys("otwo<Esc>");
    assert_eq!(line(&h, 3), "  // two");
}

#[test]
fn enter_continues_a_css_block_comment() {
    let mut h = with_lang("<style>\n  /* on|e\n  */\n</style>\n", "html");
    h.keys("A<CR>two<Esc>");
    assert_eq!(line(&h, 3), "   * two");
}

#[test]
fn enter_after_a_case_label_indents_as_javascript() {
    let mut h = with_lang("<script>\nswitch (x) {\ncase |1:\n}\n</script>\n", "html");
    h.keys("A<CR>a();<Esc>");
    assert_eq!(h.text().lines().nth(3), Some("\ta();"), "{}", h.text());
}

#[test]
fn reindent_uses_the_rules_of_the_script() {
    let src = "<script>\nfunction f() { // |{\na();\n  }\n</script>\n";
    let mut h = with_lang(src, "html");
    h.keys("3G=2j");
    assert_eq!(
        h.text(),
        "<script>\nfunction f() { // {\n\ta();\n}\n</script>\n"
    );
}

/// The default indent of a language applies in its region.
#[test]
fn indent_uses_the_width_of_the_embedded_language() {
    let mut h = with_lang("```json\n|{}\n```\n", "markdown");
    h.keys(">>");
    assert_eq!(line(&h, 2), "  {}");
}

#[test]
fn text_objects_work_in_a_script() {
    let h = page("9Gvaf");
    assert_eq!(selection(&h), "function f(a) {\n    return a * 2;\n  }");
}

#[test]
fn function_motion_goes_into_a_script() {
    let h = page("]f");
    let (view, doc) = h.app.editor.current();
    assert_eq!(doc.text.char_to_line(view.cursors.primary().pos), 7);
}

#[test]
fn widen_grows_through_the_nodes_of_the_script() {
    let mut h = page("9Gfa");
    h.keys("<C-9>");
    assert_eq!(selection(&h), "a");
    h.keys("<C-9>");
    assert_eq!(selection(&h), "a * 2");
}

/// `=` in a script reads the JavaScript indent query: the rules alone
/// cannot indent a statement that goes on over two lines.
#[test]
fn reindent_reads_the_indent_query_of_the_region() {
    let src =
        "<div>\n\t<script>\n\tfunction f() {\nconst y =\ncompute(a);\n}\n\t</script>\n</div>\n";
    let mut h = with_lang(&format!("|{src}"), "html");
    h.keys("=G");
    assert_eq!(
        h.text(),
        "<div>\n\t<script>\n\tfunction f() {\n\t\tconst y =\n\t\t\tcompute(a);\n\t}\n\t</script>\n</div>\n"
    );
}

/// CSS has no indent query, so it keeps its indent relative to the tag.
#[test]
fn reindent_keeps_the_relative_indent_of_a_region_without_a_query() {
    let src = "<div>\n<style>\n.a {\n      color: navy;\n}\n</style>\n</div>\n";
    let mut h = with_lang(&format!("|{src}"), "html");
    h.keys("=G");
    assert_eq!(
        h.text(),
        "<div>\n\t<style>\n\t.a {\n\t      color: navy;\n\t}\n\t</style>\n</div>\n"
    );
}

#[test]
fn reindent_leaves_a_sql_string_in_go_unchanged() {
    let src = "package p\n\nfunc f() {\nx := `-- name: X :one\n   SELECT (\n1)\n`\n}\n";
    let mut h = with_lang(&format!("|{src}"), "go");
    h.keys("=G");
    assert_eq!(
        h.text(),
        "package p\n\nfunc f() {\n\tx := `-- name: X :one\n   SELECT (\n1)\n`\n}\n"
    );
}

/// In Markdown the indent is a part of the text, but not in the code of a
/// fence with another language.
#[test]
fn reindent_in_markdown_changes_only_the_code_of_fences() {
    let src = "- a\n    b\n\n```rust\nfn f() {\ng();\n}\n```\n  c\n";
    let mut h = with_lang(&format!("|{src}"), "markdown");
    h.keys("=G");
    assert_eq!(
        h.text(),
        "- a\n    b\n\n```rust\nfn f() {\n\tg();\n}\n```\n  c\n"
    );
}

#[test]
fn reindent_on_markdown_prose_says_why_nothing_changes() {
    let mut h = with_lang("|a\n    b\n", "markdown");
    h.keys("=G");
    assert_eq!(h.text(), "a\n    b\n");
    let want = "`=` cannot indent markdown without a language server";
    assert_eq!(h.message(), Some(want.to_string()));
}

#[test]
fn open_below_reads_the_indent_query_of_the_region() {
    let mut h = with_lang(
        "<script>\nfunction f() {\n\tconst y =|\n}\n</script>\n",
        "html",
    );
    h.keys("ocompute();<Esc>");
    assert_eq!(
        h.text().lines().nth(3),
        Some("\t\tcompute();"),
        "{}",
        h.text()
    );
    let mut h = with_lang("```rust\nfn f() {\n\tlet y =|\n}\n```\n", "markdown");
    h.keys("A<CR>g();<Esc>");
    assert_eq!(h.text().lines().nth(3), Some("\t\tg();"), "{}", h.text());
}
