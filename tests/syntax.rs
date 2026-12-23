//! Tree-sitter highlighting: scopes at positions, incremental updates and
//! the limits.

use ropey::Rope;
use vibi::config::filetypes::Filetypes;
use vibi::core::changeset::{ChangeSet, Edit};
use vibi::editor::document::{DocId, Document};
use vibi::syntax::{MAX_BYTES, Syntax};
use vibi::testing::harness::Harness;

/// The scope of the highlight that covers char `pos` (the innermost one).
fn scope_at(syntax: &Syntax, text: &Rope, pos: usize) -> Option<String> {
    let line = text.char_to_line(pos);
    syntax
        .highlights(text, line..line + 1)
        .iter()
        .rev()
        .find(|h| h.start <= pos && pos < h.end)
        .map(|h| h.scope.to_string())
}

#[test]
fn rust_keywords_highlighted() {
    let text = Rope::from_str("fn main() {\n    let x = \"hi\"; // note\n}\n");
    let syntax = Syntax::parse(&text, "rust").expect("rust has a grammar");
    assert!(scope_at(&syntax, &text, 0).is_some_and(|s| s.starts_with("keyword")));
    assert!(scope_at(&syntax, &text, 3).is_some_and(|s| s.starts_with("function")));
    assert!(scope_at(&syntax, &text, 25).is_some_and(|s| s.starts_with("string")));
    assert!(scope_at(&syntax, &text, 32).is_some_and(|s| s.starts_with("comment")));
}

#[test]
fn other_languages_parse() {
    for (lang, src) in [
        ("toml", "[a]\nb = 1\n"),
        ("markdown", "# Title\n\ntext\n"),
        ("json", "{\"a\": 1}\n"),
        ("python", "def f():\n    return 1\n"),
        ("javascript", "const a = 1;\n"),
        ("typescript", "let a: number = 1;\n"),
        ("typescriptreact", "const a = <div />;\n"),
        ("go", "package main\n"),
        ("shellscript", "echo hi\n"),
        ("c", "int main(void) { return 0; }\n"),
        ("lua", "local a = 1\n"),
        ("html", "<p>hi</p>\n"),
        ("css", "a { color: red; }\n"),
        ("yaml", "a: 1\n"),
        ("ruby", "def hi\n  puts 1\nend\n"),
        ("fish", "set -l a 1\n"),
        ("dockerfile", "FROM rust:1\n"),
        ("sql", "SELECT 1;\n"),
    ] {
        let text = Rope::from_str(src);
        let syntax = Syntax::parse(&text, lang).unwrap_or_else(|| panic!("{lang} has a grammar"));
        assert!(
            !syntax.highlights(&text, 0..1).is_empty(),
            "{lang} has highlights"
        );
    }
}

#[test]
fn unknown_language_no_syntax() {
    assert!(Syntax::parse(&Rope::from_str("hello"), "plaintext").is_none());
}

#[test]
fn rule_sets_language_on_open() {
    let dir = std::env::temp_dir().join(format!("vibi-syntax-rule-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the temp directory");
    let path = dir.join("deploy.yaml.tpl");
    std::fs::write(&path, "a: 1\n").expect("the test file");
    let mut rules = Filetypes::default();
    rules.add(".yaml.tpl", "yaml");
    let (doc, _) = Document::open(DocId(1), &path, &rules).expect("the file opens");
    assert_eq!(doc.language(), Some("yaml"));
    assert!(doc.syntax.is_some());
    let (doc, _) = Document::open(DocId(2), &path, &Filetypes::default()).expect("the file opens");
    assert_eq!(doc.language(), None);
    assert!(doc.syntax.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn new_file_gets_its_language_on_open() {
    let dir = std::env::temp_dir().join(format!("vibi-syntax-new-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the temp directory");
    let path = dir.join("new.rs");
    let _ = std::fs::remove_file(&path);
    let (doc, _) = Document::open(DocId(1), &path, &Filetypes::default()).expect("a new buffer");
    assert_eq!(doc.language(), Some("rust"));
    assert!(doc.syntax.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn huge_file_disables_syntax() {
    let text = Rope::from_str(&"let a = 1;\n".repeat(MAX_BYTES / 10));
    assert!(Syntax::parse(&text, "rust").is_none());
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

#[test]
fn incremental_update_matches_full_parse() {
    let pieces = [
        "fn ",
        "let x = 1;",
        "\n",
        "{",
        "}",
        "\"s\"",
        "// c\n",
        "é",
        "日本",
        "x",
        "",
    ];
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut text = Rope::from_str("fn main() {\n    let a = \"b\";\n}\n");
    let mut syntax = Syntax::parse(&text, "rust").expect("rust");
    for _ in 0..300 {
        let len = text.len_chars();
        let start = rng.next(len + 1);
        let end = (start + rng.next(4)).min(len);
        let insert = pieces[rng.next(pieces.len())];
        let cs = ChangeSet::from_edits(
            len,
            [Edit {
                start,
                end,
                text: Some(insert.to_string()),
            }],
        );
        let old = text.clone();
        cs.apply(&mut text);
        syntax.update(&cs, &old, &text);
        let fresh = Syntax::parse(&text, "rust").expect("rust");
        assert_eq!(
            syntax.sexp(),
            fresh.sexp(),
            "after editing {:?}",
            text.to_string()
        );
    }
}

#[test]
fn rust_highlight_screen() {
    let mut h = Harness::with_size("", 50, 8);
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.rs");
    h.keys(&format!(":e {}<CR>", path.display()));
    assert!(h.app.editor.current().1.syntax.is_some());
    let theme = h.app.editor.config.theme.clone();
    let keyword = theme.get("keyword").fg;
    let surface = &h.app.backend().screen;
    let cells = (0..surface.area.h).flat_map(|y| (0..surface.area.w).map(move |x| (x, y)));
    let styled = cells
        .filter_map(|(x, y)| surface.get(x, y))
        .any(|c| c.style.fg == keyword);
    assert!(styled, "a keyword is drawn in the keyword color");
}

#[test]
fn ruby_keywords_strings_and_comments() {
    let text = Rope::from_str("def hi(name)\n  puts \"yo #{name}\" # note\nend\n");
    let syntax = Syntax::parse(&text, "ruby").expect("ruby has a grammar");
    assert!(scope_at(&syntax, &text, 0).is_some_and(|s| s.starts_with("keyword")));
    assert!(scope_at(&syntax, &text, 4).is_some_and(|s| s.starts_with("function")));
    assert!(scope_at(&syntax, &text, 22).is_some_and(|s| s.starts_with("string")));
    assert!(scope_at(&syntax, &text, 36).is_some_and(|s| s.starts_with("comment")));
}

#[test]
fn ruby_variables_are_not_methods() {
    let text = Rope::from_str("x = 1\nputs x\n");
    let syntax = Syntax::parse(&text, "ruby").expect("ruby has a grammar");
    assert_eq!(scope_at(&syntax, &text, 0), None, "x = 1");
    assert_eq!(scope_at(&syntax, &text, 11), None, "puts x");
    assert!(scope_at(&syntax, &text, 6).is_some_and(|s| s.starts_with("function")));
}

/// The scopes of the Markdown layers: the block grammar and the inline
/// grammar, one after the other.
#[test]
fn markdown_has_block_and_inline_scopes() {
    let src = "# Title\n\nsome `code`, **bold**, *it* and [a link](http://x.y).\n";
    let text = Rope::from_str(src);
    let syntax = Syntax::parse(&text, "markdown").expect("markdown has a grammar");
    let at = |needle: &str| {
        let byte = src.find(needle).expect("needle in the source");
        scope_at(&syntax, &text, src[..byte].chars().count())
    };
    assert_eq!(at("Title").as_deref(), Some("markup.heading"));
    assert_eq!(at("code").as_deref(), Some("markup.raw"));
    assert_eq!(at("bold").as_deref(), Some("markup.bold"));
    assert_eq!(at("it*").as_deref(), Some("markup.italic"));
    assert_eq!(at("a link").as_deref(), Some("markup.link"));
    assert_eq!(at("http").as_deref(), Some("markup.link.url"));
}

#[test]
fn markdown_inline_follows_edits() {
    let mut text = Rope::from_str("a `b\n");
    let mut syntax = Syntax::parse(&text, "markdown").expect("markdown has a grammar");
    assert_eq!(scope_at(&syntax, &text, 3), None, "no closing backtick");
    let old = text.clone();
    let cs = ChangeSet::from_edits(
        old.len_chars(),
        [Edit {
            start: 4,
            end: 4,
            text: Some("`".into()),
        }],
    );
    cs.apply(&mut text);
    syntax.update(&cs, &old, &text);
    assert_eq!(scope_at(&syntax, &text, 3).as_deref(), Some("markup.raw"));
}

#[test]
fn fish_and_dockerfile_scopes() {
    let text = Rope::from_str("if test -n \"$a\" # c\n    echo hi\nend\n");
    let fish = Syntax::parse(&text, "fish").expect("fish has a grammar");
    assert!(scope_at(&fish, &text, 0).is_some_and(|s| s.starts_with("keyword")));
    assert!(scope_at(&fish, &text, 11).is_some_and(|s| s.starts_with("string")));
    assert!(scope_at(&fish, &text, 18).is_some_and(|s| s.starts_with("comment")));
    let text = Rope::from_str("FROM rust:1 AS b\n# c\nLABEL a=\"x\"\n");
    let docker = Syntax::parse(&text, "dockerfile").expect("dockerfile has a grammar");
    assert!(scope_at(&docker, &text, 0).is_some_and(|s| s.starts_with("keyword")));
    assert!(scope_at(&docker, &text, 17).is_some_and(|s| s.starts_with("comment")));
    assert!(scope_at(&docker, &text, 29).is_some_and(|s| s.starts_with("string")));
}

/// The scopes of every grammar all have a style in the theme, or are
/// listed here as meant to be plain.
#[test]
fn every_scope_has_a_style() {
    let theme = vibi::config::themes::dark();
    let plain = [
        "variable",
        "embedded",
        "none",
        "punctuation.special",
        "spell",
        "nospell",
    ];
    for lang in [
        "rust",
        "python",
        "shellscript",
        "fish",
        "dockerfile",
        "yaml",
        "json",
        "toml",
        "go",
        "sql",
    ] {
        let config = vibi::syntax::languages::for_id(lang).expect("grammar");
        let query = config.query().expect("query");
        for name in query.capture_names() {
            let scope = vibi::syntax::canonical_scope(name);
            let styled = theme.get(scope) != vibi::ui::style::Style::new();
            assert!(
                styled || plain.contains(&scope),
                "{lang}: {scope} has no style"
            );
        }
    }
}
