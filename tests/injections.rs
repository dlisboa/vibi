//! Injections: one language inside another. Colors, the language at a
//! position and incremental updates of the layers.

use ropey::Rope;
use vibi::core::changeset::{ChangeSet, Edit};
use vibi::syntax::{MAX_INJECTED_BYTES, Syntax};

const HTML: &str = include_str!("fixtures/sample.html");

/// The scope of the highlight painted last on char `pos`.
fn scope_at(syntax: &Syntax, text: &Rope, pos: usize) -> Option<String> {
    let line = text.char_to_line(pos);
    syntax
        .highlights(text, line..line + 1)
        .iter()
        .rev()
        .find(|h| h.start <= pos && pos < h.end)
        .map(|h| h.scope.to_string())
}

/// The char index of the first `needle` in `src`.
fn at(src: &str, needle: &str) -> usize {
    let byte = src.find(needle).expect("needle in the source");
    src[..byte].chars().count()
}

/// The scope at the first `needle` of `src`, parsed as `language`.
fn scope_of(language: &str, src: &str, needle: &str) -> Option<String> {
    let text = Rope::from_str(src);
    let syntax = Syntax::parse(&text, language).expect("a grammar");
    scope_at(&syntax, &text, at(src, needle))
}

fn starts(scope: Option<String>, prefix: &str) -> bool {
    scope.is_some_and(|s| s.starts_with(prefix))
}

#[test]
fn html_style_and_script_have_colors() {
    assert!(starts(scope_of("html", HTML, "div class"), "tag"));
    assert!(starts(scope_of("html", HTML, "color: navy"), "property"));
    assert!(starts(scope_of("html", HTML, "function greet"), "keyword"));
    assert!(starts(scope_of("html", HTML, "\"hello \""), "string"));
}

#[test]
fn markdown_fence_is_highlighted() {
    let src = "# T\n\n```rust\nfn main() {}\n```\n\n```js\nlet a = 1;\n```\n";
    assert!(starts(scope_of("markdown", src, "fn main"), "keyword"));
    assert!(starts(scope_of("markdown", src, "let a"), "keyword"));
}

#[test]
fn markdown_fence_of_an_unknown_language_has_no_colors() {
    let src = "```nope\nfn main() {}\n```\n";
    assert_eq!(scope_of("markdown", src, "fn").as_deref(), Some("none"));
}

#[test]
fn injections_nest() {
    let src = "# T\n\n<div>\n<script>\nlet deep = 1;\n</script>\n</div>\n";
    assert!(starts(scope_of("markdown", src, "let deep"), "keyword"));
}

#[test]
fn javascript_tagged_template_is_highlighted() {
    let src = "const a = html`<b>x</b>`;\n";
    assert!(starts(scope_of("javascript", src, "b>x"), "tag"));
}

#[test]
fn dockerfile_run_is_highlighted_as_shell() {
    let src = "FROM rust:1\nRUN if true; then echo hi; fi\n";
    assert!(starts(scope_of("dockerfile", src, "then echo"), "keyword"));
}

#[test]
fn rust_macro_bodies_stay_in_the_rust_layer() {
    let text = Rope::from_str("fn main() {\n    println!(\"{}\", a + b);\n}\n");
    let syntax = Syntax::parse(&text, "rust").expect("rust");
    assert_eq!(syntax.sexp().lines().count(), 1);
}

#[test]
fn a_text_over_the_limit_has_no_injected_layers() {
    let script = "<script>\nlet a = 1;\n</script>\n";
    let small = Rope::from_str(script);
    let large = Rope::from_str(&script.repeat(MAX_INJECTED_BYTES / script.len() + 1));
    let layers = |text: &Rope| {
        Syntax::parse(text, "html")
            .expect("html")
            .sexp()
            .lines()
            .count()
    };
    assert_eq!(layers(&small), 2);
    assert_eq!(layers(&large), 1);
}

/// The colors of the whole text, as (start, end, scope), in paint order.
fn colors(syntax: &Syntax, text: &Rope) -> Vec<(usize, usize, String)> {
    syntax
        .highlights(text, 0..text.len_lines())
        .iter()
        .map(|h| (h.start, h.end, h.scope.to_string()))
        .collect()
}

/// A tiny xorshift generator, for repeatable random edits.
struct Rng(u64);

impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(n.max(1)).expect("fits")).expect("fits")
    }
}

/// Apply 300 random edits to `src` and compare the colors of the updated
/// syntax with those of a fresh parse after each one.
fn random_edits(language: &str, src: &str, pieces: &[&str]) {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut text = Rope::from_str(src);
    let mut syntax = Syntax::parse(&text, language).expect("a grammar");
    for _ in 0..300 {
        let len = text.len_chars();
        let start = rng.next(len + 1);
        let end = (start + rng.next(4)).min(len);
        let edit = Edit {
            start,
            end,
            text: Some(pieces[rng.next(pieces.len())].to_string()),
        };
        let cs = ChangeSet::from_edits(len, [edit]);
        let old = text.clone();
        cs.apply(&mut text);
        syntax.update(&cs, &old, &text);
        let fresh = Syntax::parse(&text, language).expect("a grammar");
        assert_eq!(
            syntax.sexp(),
            fresh.sexp(),
            "trees after editing {:?}",
            text.to_string()
        );
        assert_eq!(
            colors(&syntax, &text),
            colors(&fresh, &text),
            "colors after editing {:?}",
            text.to_string()
        );
    }
}

#[test]
fn incremental_html_layers_match_a_full_parse() {
    let pieces = [
        "<script>",
        "</script>",
        "<style>",
        "</style>",
        "<b>",
        "a {",
        "}",
        "\n",
        "let x = 1;",
        "é",
        "",
    ];
    random_edits("html", HTML, &pieces);
}

#[test]
fn incremental_markdown_layers_match_a_full_parse() {
    let src = "# T\n\na `b` *c*\n\n```js\nlet a = 1;\n```\n\n> ```rust\n> fn f() {}\n> ```\n";
    let pieces = ["```", "```js\n", "`", "*", "\n", "> ", "x", "<b>", "日", ""];
    random_edits("markdown", src, &pieces);
}
